//! Huge pages for large blocks, on Linux: a fresh block's memory then arrives 2 MiB at a page
//! fault, not 4 KiB, which is most of what a large block costs.
//!
//! The kernel puts a huge page only where one fits whole, so the request names the whole huge
//! pages inside the block and nothing around them. It changes how that memory is backed, never its
//! bytes: a wipe is as it was. What the kernel leaves in the pages it joins is on `ZeroOnFree`'s
//! list. A kernel set to `never`, or one built without huge pages, gives none, and the block works
//! as before. A request that fails changes `errno`, so read an error of the system before a large
//! allocation.

/// The size of a huge page on x86-64, and on arm64 with pages of 4 KiB. Where they are larger
/// (arm64 with pages of 16 or 64 KiB) the kernel uses one where it fits in the range.
#[cfg(any(target_os = "linux", test))]
pub(super) const HUGE_PAGE_BYTES: usize = 2 << 20;

/// The smallest block that asks for huge pages. A block that is written in part holds up to one
/// huge page more than it would for each place written, so the size is above the text atlas's
/// largest (4 MiB), which starts as zeros and fills slowly.
#[cfg(any(target_os = "linux", test))]
pub(super) const MIN_BLOCK_BYTES: usize = 8 << 20;

/// The start and the length of the whole huge pages inside a block of `len` bytes at `start`;
/// `None` for a block under [`MIN_BLOCK_BYTES`] and one that holds none.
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

/// Asks the kernel to back the whole huge pages inside the block at `block` with huge pages. An
/// error is ignored: the block keeps its small pages.
///
/// # Safety
///
/// `block` is null or a live block of `len` bytes.
#[cfg(target_os = "linux")]
#[inline]
pub(super) unsafe fn ask(block: *mut u8, len: usize) {
    // Here, in every allocation's path, is this comparison alone.
    if len >= MIN_BLOCK_BYTES && !block.is_null() {
        // SAFETY: a live block of `len` bytes, by this function's contract.
        unsafe { ask_kernel(block, len) };
    }
}

/// The rest of [`ask`], for a large block.
///
/// # Safety
///
/// `block` is a live block of `len` bytes.
#[cfg(target_os = "linux")]
#[cold]
#[inline(never)]
unsafe fn ask_kernel(block: *mut u8, len: usize) {
    use std::ffi::{c_int, c_void};

    /// `MADV_HUGEPAGE`: 14 in Linux's `asm-generic/mman-common.h`, the header of x86-64 and arm64.
    const MADV_HUGEPAGE: c_int = 14;

    unsafe extern "C" {
        /// `int madvise(void *addr, size_t len, int advice)`.
        fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    }

    if let Some((from, len)) = whole_pages(block.addr(), len) {
        // SAFETY: `whole_pages` gives a range inside the caller's live block, whose start and
        // length are multiples of 2 MiB, so of every page size below that. `MADV_HUGEPAGE` changes
        // no byte and unmaps nothing. It writes no memory of ours but `errno`.
        unsafe { madvise(block.with_addr(from).cast(), len, MADV_HUGEPAGE) };
    }
}

/// Only Linux asks: on Android a phone's memory counts for more than the page faults, and it is
/// not measured there; Apple's systems and Windows have no such call.
///
/// # Safety
///
/// None to keep; the Linux function has a duty.
#[cfg(not(target_os = "linux"))]
#[inline]
pub(super) unsafe fn ask(_block: *mut u8, _len: usize) {}
