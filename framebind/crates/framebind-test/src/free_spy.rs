//! An opt-in allocator that notices a freed block which still holds a marker text, for tests
//! that pin an order: a secret's bytes must be wiped before their block is freed.
//!
//! Install it as the global allocator of the test binary, and watch a call:
//!
//! ```
//! use framebind_test::free_spy::{FreeSpy, watch};
//!
//! #[global_allocator]
//! static SPY: FreeSpy = FreeSpy;
//!
//! let text = String::from("a marker text");
//! let ((), freed) = watch("marker", || drop(text));
//! assert_eq!(freed, 1, "the block was freed holding the marker");
//! ```
//!
//! A plain buffer must turn secret before an edit, a cut or a collapse rewrites its text,
//! because only a secret buffer wipes the bytes it replaces; in the wrong order the old `String`
//! is freed holding the text, and `watch` counts that free. Every heap copy of the marker that
//! the code under test makes is a copy the test can see, so the marker is a `'static` literal
//! and the test keeps no heap copy of it.
//!
//! A reallocation is a new block, a copy and a free of the old block, so a growing buffer always
//! frees its old bytes, whatever the system allocator would have done in place. A new block is
//! zeroed, so a leftover of an earlier block is never counted. Watching is per
//! thread, like [`heap`](crate::heap); [`watch_every_thread`] is for code with threads of its own.
//! A binary holds one global allocator, so a test binary installs this one, or a counting allocator
//! that wraps it and passes every call on to it (as `framebind-linux`'s tests wrap it in
//! `framebind_host::testing::heap::Counting`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

thread_local! {
    /// The marker bytes while this thread watches, else empty. Const-initialised and without a
    /// destructor, so the allocator reads it without allocating.
    static MARKER: Cell<&'static [u8]> = const { Cell::new(&[]) };
    /// The blocks freed with the marker in them since `watch` began.
    static LEAKS: Cell<u32> = const { Cell::new(0) };
}

/// The marker that every thread looks for, during [`watch_every_thread`]; null for none.
static SHARED: AtomicPtr<&'static str> = AtomicPtr::new(std::ptr::null_mut());
/// The blocks that any thread freed with it.
static SHARED_LEAKS: AtomicU32 = AtomicU32::new(0);

/// A global allocator that wraps the system's and, while [`watch`] runs on the calling thread,
/// scans each block freed for the marker text.
#[derive(Debug)]
pub struct FreeSpy;

/// Counts the block if it holds the marker. Never allocates and never panics.
///
/// # Safety
///
/// `ptr` must point to `size` readable bytes.
unsafe fn scan(ptr: *const u8, size: usize) {
    // SAFETY: the caller says `ptr` points to `size` readable bytes.
    unsafe { scan_for_every_thread(ptr, size) };
    let Ok(marker) = MARKER.try_with(Cell::get) else {
        return;
    };
    if marker.is_empty() || size < marker.len() {
        return;
    }
    // SAFETY: the caller says `ptr` points to `size` readable bytes, and nothing writes the
    // block while this shared slice lives.
    let block = unsafe { std::slice::from_raw_parts(ptr, size) };
    if block.windows(marker.len()).any(|w| w == marker) {
        let _ = LEAKS.try_with(|n| n.set(n.get() + 1));
    }
}

/// As [`scan`], for the marker that every thread looks for.
///
/// # Safety
///
/// `ptr` must point to `size` readable bytes.
unsafe fn scan_for_every_thread(ptr: *const u8, size: usize) {
    let shared = SHARED.load(Ordering::Acquire);
    if shared.is_null() {
        return;
    }
    // SAFETY: `watch_every_thread` stores nothing else than a box that it leaked, so what is not
    // null points to a text that is never freed.
    let marker = unsafe { *shared }.as_bytes();
    if size < marker.len() {
        return;
    }
    // SAFETY: the caller says `ptr` points to `size` readable bytes, and nothing writes the block
    // while this shared slice lives.
    let block = unsafe { std::slice::from_raw_parts(ptr, size) };
    if block.windows(marker.len()).any(|window| window == marker) {
        SHARED_LEAKS.fetch_add(1, Ordering::SeqCst);
    }
}

// SAFETY: every method passes the caller's arguments to the system allocator and returns its
// result, so the system allocator's guarantees hold. `realloc` is an allocation, a copy of the
// shorter size and a free, through those same methods. The scan only reads the block about to
// be freed and touches const-initialised thread-locals, so it never allocates and never unwinds.
unsafe impl GlobalAlloc for FreeSpy {
    /// Zeroed, so what the scan finds in a block was written while the block was in use. A block
    /// at an address that held the marker before, freed with nobody watching, would else be
    /// counted for the bytes its new owner never wrote.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which is
        // `alloc_zeroed`'s too; `layout` is passed on.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract; `layout` is
        // passed on.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
            return std::ptr::null_mut();
        };
        // SAFETY: `new_layout` is a valid layout, as `GlobalAlloc::alloc` needs.
        let new = unsafe { self.alloc(new_layout) };
        if !new.is_null() {
            // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract: `ptr` is a live
            // block of `layout.size()` bytes from this allocator. `new` is a different, live
            // block of `new_size` bytes, so the two do not overlap and both hold the count.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        new
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds `GlobalAlloc::dealloc`'s contract: `ptr` is a live block
        // of `layout.size()` bytes from this allocator, read here before it is freed.
        unsafe {
            scan(ptr, layout.size());
            System.dealloc(ptr, layout);
        }
    }
}

/// Ends the watch of this thread when dropped, so a panic in the watched code leaves none on.
struct Watching;

impl Drop for Watching {
    fn drop(&mut self) {
        let _ = MARKER.try_with(|m| m.set(&[]));
    }
}

/// Runs `f` with this thread watching for `marker`, and returns its value with the count.
fn run<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    LEAKS.with(|n| n.set(0));
    MARKER.with(|m| m.set(marker.as_bytes()));
    let _ends = Watching;
    let value = f();
    (value, LEAKS.with(Cell::get))
}

/// Runs `f` and returns its value with how many blocks this thread freed while it ran that
/// held `marker`. Calls do not nest.
///
/// # Panics
///
/// When `marker` is empty (it would match every block), and when [`FreeSpy`] is not this
/// binary's global allocator: a control block freed before `f` runs must be counted, so a test
/// cannot pass by watching nothing.
pub fn watch<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    assert!(!marker.is_empty(), "an empty marker matches every block");
    let (_, seen) = run("spy-control", || {
        drop(std::hint::black_box(String::from("framebind-spy-control")));
    });
    assert_eq!(
        seen, 1,
        "FreeSpy is not this test binary's global allocator"
    );
    run(marker, f)
}

/// As [`watch`], for the blocks that every thread of the test binary frees: for code that hands a
/// text to a thread of its own. `f` returns once those threads are done with the text.
///
/// Its calls take turns. A test beside it that frees the same marker is counted too, so each has a
/// marker of its own. Each call leaks two words.
///
/// # Panics
///
/// As [`watch`].
pub fn watch_every_thread<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    /// Ends the watch when dropped, so a panic in the watched code leaves none on.
    struct Ends;

    impl Drop for Ends {
        fn drop(&mut self) {
            SHARED.store(std::ptr::null_mut(), Ordering::SeqCst);
        }
    }

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    // Checks the marker and the allocator.
    let ((), _) = watch(marker, || {});
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    SHARED_LEAKS.store(0, Ordering::SeqCst);
    let ends = Ends;
    SHARED.store(Box::into_raw(Box::new(marker)), Ordering::SeqCst);
    let value = f();
    drop(ends);
    (value, SHARED_LEAKS.load(Ordering::SeqCst))
}

/// The 32 bytes the probe of [`boxed_secret_frees`] puts in its block: two words of lower-case
/// letters, then the same words in upper case, which the probe makes by clearing bit 5 of each
/// byte, so no single copy fills the block.
const BOXED_MARKER: &str = "framebindsecretsFRAMEBINDSECRETS";
const BOXED_LOW: (u64, u64) = (
    u64::from_le_bytes(*b"framebin"),
    u64::from_le_bytes(*b"dsecrets"),
);
const TO_UPPER: u64 = !0x2020_2020_2020_2020;

/// Four words, the size of a 256-bit key. `repr(C)` keeps the fields in order, so the block holds
/// the marker's bytes in order (every target of this workspace is little-endian, as
/// `from_le_bytes` above assumes).
#[repr(C)]
struct Secret32 {
    a: u64,
    b: u64,
    c: u64,
    d: u64,
}

/// Reads each word, so the block is used, and keeps no pointer to it.
#[inline(never)]
fn read_secret(s: &Secret32) -> u64 {
    black_box(s.a) ^ black_box(s.b).rotate_left(7) ^ black_box(s.c) ^ black_box(s.d)
}

/// Boxes the four words, lends the box to a reader and drops it. The box has a fixed size, is
/// written at fixed offsets and does not escape: the block an optimiser may take off the heap.
#[inline(never)]
fn box_and_drop(words: (u64, u64)) -> u64 {
    let (x, y) = black_box(words);
    let secret = Box::new(Secret32 {
        a: x,
        b: y,
        c: x & TO_UPPER,
        d: y & TO_UPPER,
    });
    read_secret(&secret)
}

/// Puts a 32-byte secret in a `Box`, drops it, and returns how many blocks were freed holding
/// it: 1 when the build keeps the box on the heap, where the global allocator frees it (and
/// `ZeroOnFree` wipes it); 0 when the compiler moved the block to the stack and deleted its
/// free, as forge 0.2.0's `heap2stack` pass does. The probe lives in this library, not in the
/// test binary: forge inlines the allocator shim into the crate that declares the
/// `#[global_allocator]` before that pass runs, so only a library's boxes show it, as the
/// framework's and an app's crates are.
///
/// # Panics
///
/// When [`FreeSpy`] is not this binary's global allocator, as [`watch`].
pub fn boxed_secret_frees() -> u32 {
    let ((), freed) = watch(BOXED_MARKER, || {
        black_box(box_and_drop(BOXED_LOW));
    });
    freed
}
