//! A global allocator that zeroes every block before it frees it.
//!
//! System allocators leave freed bytes in place until they are reused, so a secret that passed
//! through any heap buffer would stay readable.
//!
//! An allocator can run anywhere, even while a thread's locals are destroyed. So apart from the
//! inner allocator and `madvise` on Linux, no method makes a system call, allocates, locks, uses a
//! thread-local or unwinds.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt;
use std::ptr;

mod huge_pages;

/// A global allocator that zeroes every block before it frees it, over an inner allocator.
///
/// `realloc` always allocates, copies and frees, since the inner `realloc` could move a block and
/// free the old one unwiped, or shrink it and leave the tail. On Linux, blocks of 8 MiB or more ask
/// the kernel for huge pages.
///
/// It does not wipe:
///
/// - blocks still in use, leaked, or alive when the process is killed;
/// - copies on the stack and in registers, which include blocks that the compiler optimises away. A
///   secret's own type should therefore still zeroize its data;
/// - memory mapped outside the allocator, and memory that C code or another allocator frees;
/// - old pages that the kernel leaves behind when it moves, swaps or joins pages. The kernel clears
///   them before another process gets them, but root or a memory image can read them;
/// - on Android, the inline bytes of `thread_local!` values, which std allocates with `System`
///   directly (`sys/thread_local/os.rs`). Keep a secret in a heap buffer there, or zeroize it in
///   the value's `Drop`;
/// - the Java heap and graphics memory.
///
/// Every free writes to the whole block, including capacity that was never used, and a growing
/// `Vec` copies and wipes at each growth. On Linux a large block that is only partly written can
/// hold up to 2 MiB more for each place written.
///
/// An app installs it with `#[global_allocator]`:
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
    /// Over the system allocator.
    pub const fn system() -> Self {
        Self { inner: System }
    }
}

impl<A> ZeroOnFree<A> {
    /// Over `inner`, for an app with its own allocator.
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
    /// Zeroes the block at `ptr`, then frees it through the inner allocator.
    ///
    /// # Safety
    ///
    /// The contract of `GlobalAlloc::dealloc`.
    unsafe fn wipe_and_free(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: by this function's contract, `ptr` is a live block of `layout.size()` bytes.
        unsafe { ptr::write_bytes(ptr, 0, layout.size()) };
        // SAFETY: the same block, now initialised, and written by nothing else while this slice
        // lives.
        let wiped = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
        // An `asm!` statement that takes the pointer (`barrier.rs` in zeroize). The compiler has to
        // assume that it reads the block, so it cannot remove the zeros as dead stores.
        zeroize::optimization_barrier(wiped);
        // SAFETY: `ptr` came from the inner allocator with `layout` and is still allocated.
        unsafe { self.inner.dealloc(ptr, layout) }
    }
}

// SAFETY: every block comes from the inner allocator with the caller's size and alignment and goes
// back with the same layout, so `inner` upholds the contract. The methods do not unwind as long as
// `inner` does not.
unsafe impl<A: GlobalAlloc> GlobalAlloc for ZeroOnFree<A> {
    /// # Safety
    ///
    /// The contract of `GlobalAlloc::alloc`.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract of `alloc`, which is also the inner allocator's.
        let block = unsafe { self.inner.alloc(layout) };
        // SAFETY: null, or the live block just allocated.
        unsafe { huge_pages::ask(block, layout.size()) };
        block
    }

    /// # Safety
    ///
    /// The contract of `GlobalAlloc::alloc_zeroed`.
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as in `alloc`.
        let block = unsafe { self.inner.alloc_zeroed(layout) };
        // SAFETY: null, or the live block just allocated.
        unsafe { huge_pages::ask(block, layout.size()) };
        block
    }

    /// # Safety
    ///
    /// The contract of `GlobalAlloc::dealloc`.
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds the contract of `dealloc`, and the inner allocator made the
        // block with this `layout`.
        unsafe { self.wipe_and_free(ptr, layout) }
    }

    /// Written out even though the trait's default does the same today: a later default could call
    /// the inner `realloc`.
    ///
    /// # Safety
    ///
    /// The contract of `GlobalAlloc::realloc`.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the alignment comes from a `Layout`, and `realloc`'s caller guarantees that
        // `new_size` is not zero and does not overflow `isize` when rounded up to it.
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        // SAFETY: `new_layout` has a non-zero size.
        let new_ptr = unsafe { self.inner.alloc(new_layout) };
        if new_ptr.is_null() {
            // On failure the caller keeps the old block, unchanged.
            return new_ptr;
        }
        // SAFETY: the live block just allocated.
        unsafe { huge_pages::ask(new_ptr, new_size) };
        // SAFETY: both blocks are live and at least this long, and two live blocks do not overlap.
        // The bytes may be uninitialised, which a raw copy allows.
        unsafe { ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size)) };
        // SAFETY: the inner allocator made `ptr` with `layout`, and the caller does not use it
        // after a successful `realloc`.
        unsafe { self.wipe_and_free(ptr, layout) };
        new_ptr
    }
}

#[cfg(test)]
mod tests;
