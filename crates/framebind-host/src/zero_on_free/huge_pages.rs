//! Huge pages for large blocks on Linux: a page fault then maps 2 MiB instead of 4 KiB, and page
//! faults are most of a large block's cost.
//!
//! It never changes a block's bytes. If the kernel gives no huge pages, the block works as before.
//! A failed request changes `errno`, so read a system error before a large allocation.

/// On x86-64, and on arm64 with 4 KiB pages. With larger pages the kernel uses its own size where
/// it fits.
#[cfg(any(target_os = "linux", test))]
pub(super) const HUGE_PAGE_BYTES: usize = 2 << 20;

/// The smallest block that asks for huge pages. It is above the text atlas's 4 MiB, which fills
/// slowly and would hold up to one huge page more for each place written.
#[cfg(any(target_os = "linux", test))]
pub(super) const MIN_BLOCK_BYTES: usize = 8 << 20;

/// The start and length of the whole huge pages inside a block. `None` if it is smaller than
/// [`MIN_BLOCK_BYTES`].
#[cfg(any(target_os = "linux", test))]
pub(super) fn whole_pages(start: usize, len: usize) -> Option<(usize, usize)> {
    if len < MIN_BLOCK_BYTES {
        return None;
    }
    let from = start.checked_next_multiple_of(HUGE_PAGE_BYTES)?;
    let end = start.checked_add(len)?;
    let to = end - end % HUGE_PAGE_BYTES;
    (from < to).then(|| (from, to - from))
}

/// Asks the kernel to back the block at `block` with huge pages. Errors are ignored.
///
/// # Safety
///
/// `block` is null or a live block of `len` bytes.
#[cfg(target_os = "linux")]
#[inline]
pub(super) unsafe fn ask(block: *mut u8, len: usize) {
    // Every allocation runs this, so the rest is in a function of its own.
    if len >= MIN_BLOCK_BYTES && !block.is_null() {
        // SAFETY: a live block of `len` bytes, by this function's contract.
        unsafe { ask_kernel(block, len) };
    }
}

/// The slow path of [`ask`].
///
/// # Safety
///
/// `block` is a live block of `len` bytes.
#[cfg(target_os = "linux")]
#[cold]
#[inline(never)]
unsafe fn ask_kernel(block: *mut u8, len: usize) {
    use std::ffi::{c_int, c_void};

    /// Linux's `asm-generic/mman-common.h`.
    const MADV_HUGEPAGE: c_int = 14;

    unsafe extern "C" {
        /// `int madvise(void *addr, size_t len, int advice)`.
        fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    }

    if let Some((from, len)) = whole_pages(block.addr(), len) {
        // SAFETY: the range lies inside the caller's live block and is aligned to 2 MiB.
        // `MADV_HUGEPAGE` changes no byte and unmaps nothing.
        unsafe { madvise(block.with_addr(from).cast(), len, MADV_HUGEPAGE) };
    }
}

/// Does nothing. Android would allow it, but memory matters more on a phone than page faults.
/// Apple's systems and Windows have no such call.
///
/// # Safety
///
/// No requirements. The Linux version has some.
#[cfg(not(target_os = "linux"))]
#[inline]
pub(super) unsafe fn ask(_block: *mut u8, _len: usize) {}
