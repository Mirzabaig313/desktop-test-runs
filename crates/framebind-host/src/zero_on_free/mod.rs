//! `ZeroOnFree`: a global allocator that zeroes every block before it frees it.
//!
//! The system allocator (Scudo on Android 11 and later) hands freed memory back with its
//! bytes in place until something else writes over them, and has no option to zero on free.
//! A secret that passed through any heap buffer, a shaper's or a string's growth among them,
//! then stays readable in freed memory. Zeroing at the one place every block of Rust's global
//! allocator ends covers all of them at once. What it does not cover is listed on the type.
//!
//! Beyond their calls to the inner allocator and, on Linux, one `madvise` call for a large block
//! (`huge_pages`), the methods make no system call, allocate nothing, take no lock and touch no
//! thread-local, and they do not unwind: an allocator may run anywhere, even while a
//! thread's locals are torn down, and must not unwind.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt;
use std::ptr;

mod huge_pages;

/// A global allocator that zeroes every block before it frees it, over an inner allocator.
///
/// `alloc` and `alloc_zeroed` go to the inner allocator unchanged; on Linux a block of 8 MiB or
/// more then asks the kernel for huge pages, which changes none of its bytes. `dealloc` zeroes all
/// `layout.size()` bytes of the block, then frees it through the inner allocator. `realloc`
/// never calls the inner `realloc`, which may move a block and free the old one unwiped, or
/// shrink it in place and leave the tail beyond the size a later `dealloc` reports: it
/// allocates the new block, copies the smaller of the two sizes, then zeroes and frees the
/// old block. When the new allocation fails, `realloc` returns null and the old block stays
/// allocated and unwiped, as `GlobalAlloc` requires; it is zeroed at its own free.
///
/// The zeroing is followed by `zeroize::optimization_barrier`, an `asm!` statement without
/// `nomem` or `pure` that receives the block's pointer, so the compiler has to treat the
/// block as read after the zeros are written. In the gallery's release library, built with
/// symbols and line tables and read with the NDK's `llvm-objdump` and `llvm-symbolizer`
/// (2026-11-23), every call to `free` whose inlined callers name this file follows the zeroing.
///
/// What it does not wipe:
/// - a block still in use: it is zeroed when it is freed, not before;
/// - copies on the stack and in registers;
/// - memory mapped outside the allocator: this crate's read-only font mappings
///   (`mapped_file`), and any other `mmap`;
/// - blocks that are never freed: leaked with `mem::forget` or `Box::leak`, or still held
///   when the process is killed;
/// - blocks a compiler optimises away, which are never allocated: it wipes the blocks the
///   allocator frees. LLVM removes some whose every read it can forward; forge's `heap2stack`
///   pass moves some small, fixed-size ones to the stack, and this repository's forge builds turn
///   that pass off with `FORGE_OPT_DISABLE=heap2stack` (`scripts/forge-rustc.sh`,
///   `scripts/forge-test-host.sh`); a forge build made another way keeps it on. Their bytes are
///   then stack or register copies, as above, so a secret buffer still wipes its own data with
///   `zeroize` (`AGENTS.md` rule 8);
/// - memory that another allocator frees, or that C code takes from `malloc` and frees
///   itself;
/// - copies the kernel makes of a page when it moves, swaps or joins pages: the old page goes
///   back to the kernel unwiped. The kernel clears it before another process gets it, so no
///   app can read it; root, or an image of the machine's memory, can. On Linux the request for
///   huge pages lets the kernel join the pages of a block of 8 MiB or more, and of later blocks
///   in the same part of the heap;
/// - on Android, the inline bytes of every `thread_local!` value: std's key-based thread-local
///   storage allocates each value with `System` directly and frees it unwiped (std 1.101,
///   `sys/thread_local/os.rs`). The heap buffers such a value owns go through this allocator.
///   Keep a secret in a heap buffer, or zeroize it in the value's `Drop`, which runs before the
///   free; a value on a thread that never exits is never freed;
/// - the Java heap;
/// - graphics memory: the renderer wipes its staging bytes itself
///   (`framebind-render/src/vulkan/staging/mod.rs`, D-SEC-08) and its instance ring when the
///   backend is dropped; the atlas and swapchain images are not wiped by it.
///
/// Cost: each free writes zeros over the whole block, including capacity that was reserved
/// and never written, whose pages are touched for the first time just before the free. A
/// block never grows in place, so a growing `Vec` or `String` copies and zeroes at each
/// growth. Steady frames allocate nothing (`AGENTS.md` rule 11), so they pay nothing. On Linux
/// a block of 8 MiB or more that is written only in part holds up to 2 MiB more for each place
/// written, and the first write to each of its huge pages takes longer than to a small one.
///
/// Installed as the process's allocator with `#[global_allocator]`:
///
/// ```
/// use framebind_host::ZeroOnFree;
///
/// #[global_allocator]
/// static ALLOCATOR: ZeroOnFree = ZeroOnFree::system();
/// # fn main() {}
/// ```
pub struct ZeroOnFree<A = System> {
    inner: A,
}

impl ZeroOnFree<System> {
    /// Over the system allocator (Scudo on Android 11 and later).
    pub const fn system() -> Self {
        Self { inner: System }
    }
}

impl<A> ZeroOnFree<A> {
    /// Over `inner`, for an app that keeps an allocator of its own: every block `inner`
    /// frees is zeroed first.
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

impl<A> fmt::Debug for ZeroOnFree<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ZeroOnFree")
    }
}

impl<A: GlobalAlloc> ZeroOnFree<A> {
    /// Zeroes every byte of the block at `ptr`, then frees it through the inner allocator.
    ///
    /// # Safety
    ///
    /// `ptr` is a block the inner allocator handed out with `layout`, still allocated, and
    /// nothing uses it after this call: `GlobalAlloc::dealloc`'s duties.
    unsafe fn wipe_and_free(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: by this function's contract, `ptr` is a live block of `layout.size()` bytes
        // allocated with `layout`'s alignment, so it is valid and aligned for that many byte
        // writes; a `u8` has alignment 1.
        unsafe { ptr::write_bytes(ptr, 0, layout.size()) };
        // SAFETY: the same block, now `layout.size()` initialised zero bytes, still allocated,
        // and not written through any other pointer while this shared slice lives.
        let wiped = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
        // An `asm!` statement without `nomem` or `pure` that receives the slice's pointer
        // (zeroize 1.9.1 `barrier.rs`), so the compiler has to treat the block as read here
        // and keep the zeros above as stores, not drop them as dead before the free.
        zeroize::optimization_barrier(wiped);
        // SAFETY: `ptr` came from the inner allocator with `layout` and is still allocated (this
        // function's contract), which is `GlobalAlloc::dealloc`'s duty towards `inner`.
        unsafe { self.inner.dealloc(ptr, layout) }
    }
}

// SAFETY: every block this allocator hands out comes from the inner allocator with a layout of
// the caller's size and alignment, and goes back to it with the layout it was allocated with,
// so the inner allocator's contract is kept and `GlobalAlloc`'s duties pass through. Beyond its
// calls to the inner allocator, no method allocates or locks: the rest is
// `Layout::from_size_align_unchecked`, `usize::min`, `write_bytes`, `slice::from_raw_parts`,
// `copy_nonoverlapping`, an empty `asm!` statement and, on Linux, `huge_pages::ask` (checked
// arithmetic and one `madvise` call), each called within its preconditions.
// None of them unwinds (a violated precondition aborts in a debug build, through the standard
// library's checks), so no method unwinds, given that the inner allocator keeps its own
// `GlobalAlloc` duty not to unwind.
unsafe impl<A: GlobalAlloc> GlobalAlloc for ZeroOnFree<A> {
    /// # Safety
    ///
    /// The caller keeps `GlobalAlloc::alloc`'s contract.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s duties (a non-zero size), which
        // are the inner allocator's too.
        let block = unsafe { self.inner.alloc(layout) };
        // SAFETY: null, or the live block of `layout.size()` bytes just allocated.
        unsafe { huge_pages::ask(block, layout.size()) };
        block
    }

    /// # Safety
    ///
    /// The caller keeps `GlobalAlloc::alloc_zeroed`'s contract.
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s duties, as for `alloc`.
        let block = unsafe { self.inner.alloc_zeroed(layout) };
        // SAFETY: null, or the live block of `layout.size()` bytes just allocated.
        unsafe { huge_pages::ask(block, layout.size()) };
        block
    }

    /// # Safety
    ///
    /// The caller keeps `GlobalAlloc::dealloc`'s contract.
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `GlobalAlloc::dealloc`'s caller passes a block this allocator handed out,
        // which the inner allocator handed out with this same `layout`, and does not use it
        // again: `wipe_and_free`'s contract.
        unsafe { self.wipe_and_free(ptr, layout) }
    }

    /// Written out, though the trait's default has the same steps today (allocate, copy,
    /// free through `dealloc`), so that "never the inner `realloc`" does not depend on the
    /// standard library keeping that default.
    ///
    /// # Safety
    ///
    /// The caller keeps `GlobalAlloc::realloc`'s contract.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `layout.align()` is a valid alignment (it comes from a `Layout`), and
        // `GlobalAlloc::realloc`'s caller guarantees that `new_size` is non-zero and does not
        // overflow `isize` when rounded up to that alignment: the conditions of
        // `from_size_align_unchecked`.
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        // SAFETY: `new_layout` has a non-zero size, as `GlobalAlloc::alloc` requires.
        let new_ptr = unsafe { self.inner.alloc(new_layout) };
        if new_ptr.is_null() {
            // `GlobalAlloc::realloc`'s duty on failure: the old block stays allocated and
            // unchanged, owned by the caller.
            return new_ptr;
        }
        // SAFETY: the live block of `new_size` bytes just allocated.
        unsafe { huge_pages::ask(new_ptr, new_size) };
        // SAFETY: `ptr` is live for `layout.size()` bytes (`realloc`'s caller) and `new_ptr` is
        // live for `new_size` bytes (just allocated); the smaller size fits both, and two live
        // blocks do not overlap. The bytes may be uninitialised; a raw copy moves them as they
        // are.
        unsafe { ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size)) };
        // SAFETY: `ptr` is the caller's block, which the inner allocator handed out with
        // `layout`; on success `realloc` takes it over and the caller uses only `new_ptr`.
        unsafe { self.wipe_and_free(ptr, layout) };
        new_ptr
    }
}

#[cfg(test)]
mod tests;
