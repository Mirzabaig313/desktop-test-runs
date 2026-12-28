//! An opt-in allocator that counts blocks freed with a marker text in them, for tests that a secret
//! is wiped before its memory is freed.
//!
//! Install it as the global allocator of the test binary and watch a call:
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
//! Make the marker a `'static` literal, so the test itself frees no copy of it.
//!
//! A reallocation always copies to a new block and frees the old one, so a growing buffer shows its
//! old bytes. New blocks are zeroed, so leftovers of an earlier block are not counted.
//!
//! [`watch`] sees the calling thread only; [`watch_every_thread`] is for code that uses other
//! threads. A binary has one global allocator. To count heap operations as well, wrap this one in a
//! counting allocator that passes every call on.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

thread_local! {
    /// The marker while this thread watches, else empty. Const-initialised and without a
    /// destructor, so the allocator can read it without allocating.
    static MARKER: Cell<&'static [u8]> = const { Cell::new(&[]) };
    static LEAKS: Cell<u32> = const { Cell::new(0) };
}

/// The marker of [`watch_every_thread`], or null.
static SHARED: AtomicPtr<&'static str> = AtomicPtr::new(std::ptr::null_mut());
static SHARED_LEAKS: AtomicU32 = AtomicU32::new(0);

/// The system allocator, which also scans each freed block for the marker while [`watch`] or
/// [`watch_every_thread`] runs.
#[derive(Debug)]
pub struct FreeSpy;

/// Counts the block if it holds a marker. Never allocates and never panics.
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
    if marker.is_empty() {
        return;
    }
    // SAFETY: the caller says `ptr` points to `size` readable bytes.
    if unsafe { holds(ptr, size, marker) } {
        let _ = LEAKS.try_with(|n| n.set(n.get() + 1));
    }
}

/// Whether the block holds `marker`, which must not be empty.
///
/// # Safety
///
/// `ptr` must point to `size` readable bytes.
unsafe fn holds(ptr: *const u8, size: usize, marker: &[u8]) -> bool {
    // SAFETY: the caller says `ptr` points to `size` readable bytes, and nothing writes the block
    // while this slice lives.
    let block = unsafe { std::slice::from_raw_parts(ptr, size) };
    block.windows(marker.len()).any(|window| window == marker)
}

/// As [`scan`], for the marker of [`watch_every_thread`].
///
/// # Safety
///
/// `ptr` must point to `size` readable bytes.
unsafe fn scan_for_every_thread(ptr: *const u8, size: usize) {
    let shared = SHARED.load(Ordering::Acquire);
    if shared.is_null() {
        return;
    }
    // SAFETY: a pointer in `SHARED` that is not null comes from a box that `watch_every_thread`
    // leaked, so it stays valid.
    let marker = unsafe { *shared }.as_bytes();
    // SAFETY: the caller says `ptr` points to `size` readable bytes.
    if unsafe { holds(ptr, size, marker) } {
        SHARED_LEAKS.fetch_add(1, Ordering::SeqCst);
    }
}

// SAFETY: every method passes the caller's arguments to the system allocator and returns its
// result. `realloc` is an allocation, a copy of the shorter size and a free through those same
// methods. The scan only reads the block about to be freed and const-initialised thread-locals, so
// it never allocates and never unwinds.
unsafe impl GlobalAlloc for FreeSpy {
    /// Zeroed. Otherwise a block could hold a marker that its previous owner left there while
    /// nobody watched.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract of `alloc`, which `alloc_zeroed` shares.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
            return std::ptr::null_mut();
        };
        // SAFETY: the caller guarantees that `new_size`, and so `new_layout`, is not zero.
        let new = unsafe { self.alloc(new_layout) };
        if !new.is_null() {
            // SAFETY: the caller guarantees that `ptr` is a live block of `layout.size()` bytes from
            // this allocator. `new` is another live block, of `new_size` bytes, so the two do not
            // overlap and both hold the count.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        new
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller guarantees that `ptr` is a live block of `layout.size()` bytes from
        // this allocator. It is read before it is freed.
        unsafe {
            scan(ptr, layout.size());
            System.dealloc(ptr, layout);
        }
    }
}

/// Ends the watch on drop, so a panic in the watched code does not leave it on.
struct Watching;

impl Drop for Watching {
    fn drop(&mut self) {
        let _ = MARKER.try_with(|m| m.set(&[]));
    }
}

fn run<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    LEAKS.with(|n| n.set(0));
    MARKER.with(|m| m.set(marker.as_bytes()));
    let _ends = Watching;
    let value = f();
    (value, LEAKS.with(Cell::get))
}

/// Runs `f` and returns its value with the number of blocks holding `marker` that this thread freed
/// meanwhile. Calls do not nest.
///
/// # Panics
///
/// When `marker` is empty, and when [`FreeSpy`] is not the global allocator of this binary.
pub fn watch<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    assert!(!marker.is_empty(), "an empty marker matches every block");
    let (_, seen) = run("spy-control", || {
        drop(black_box(String::from("framebind-spy-control")));
    });
    assert_eq!(
        seen, 1,
        "FreeSpy is not this test binary's global allocator"
    );
    run(marker, f)
}

/// As [`watch`], for the blocks freed on any thread. `f` must return only when the other threads
/// are done with the text.
///
/// Calls run one at a time. A test that runs beside it and frees the same marker is counted too, so
/// give each test its own marker. Each call leaks two words.
///
/// # Panics
///
/// As [`watch`].
pub fn watch_every_thread<R>(marker: &'static str, f: impl FnOnce() -> R) -> (R, u32) {
    /// Ends the watch on drop, so a panic in the watched code does not leave it on.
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

/// What [`boxed_secret_frees`] puts in its block. The second half is the first in upper case, made
/// at run time, so no other copy of the marker is as long as the block.
const BOXED_MARKER: &str = "framebindsecretsFRAMEBINDSECRETS";
const BOXED_LOW: (u64, u64) = (
    u64::from_le_bytes(*b"framebin"),
    u64::from_le_bytes(*b"dsecrets"),
);
const TO_UPPER: u64 = !0x2020_2020_2020_2020;

/// As large as a 256-bit key. `repr(C)` keeps the marker's bytes in order on a little-endian
/// target.
#[repr(C)]
struct Secret32 {
    a: u64,
    b: u64,
    c: u64,
    d: u64,
}

/// Uses the block and keeps no pointer to it.
#[inline(never)]
fn read_secret(s: &Secret32) -> u64 {
    black_box(s.a) ^ black_box(s.b).rotate_left(7) ^ black_box(s.c) ^ black_box(s.d)
}

/// The box has a fixed size and does not escape, so an optimiser may move it to the stack.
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

/// Boxes a 32-byte secret, drops it, and returns how many blocks were freed with the secret in
/// them.
///
/// 1 means that the box stayed on the heap, where a wiping global allocator reaches it. 0 means
/// that the compiler moved it to the stack, as an escape-analysis pass can, and nothing wipes it.
///
/// The probe is in this library and not in the test binary on purpose: a compiler can treat the
/// crate that declares the `#[global_allocator]` differently from the libraries it links.
///
/// # Panics
///
/// As [`watch`], when [`FreeSpy`] is not the global allocator of this binary.
pub fn boxed_secret_frees() -> u32 {
    let ((), freed) = watch(BOXED_MARKER, || {
        black_box(box_and_drop(BOXED_LOW));
    });
    freed
}
