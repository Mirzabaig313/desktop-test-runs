//! The host's page lock: `mlock` and `munlock` behind the port `framebind-text` defines
//! ([`framebind_text::PageLock`]), so the pages that hold a secret buffer's bytes stay in RAM
//! and a phone that swaps memory to flash never writes a password there.
//!
//! `mlock` does not nest: one `munlock` frees a page that two locks asked for. The host
//! therefore counts the locks on each page (`PageBook`) and calls `munlock` only for a page
//! whose count reaches zero. The count is bounded by `MAX_LOCKED_PAGES` and by the process's
//! `RLIMIT_MEMLOCK` (AOSP sets 64 KiB, which is 16 pages of 4 KiB but 4 pages of 16 KiB, so
//! the page size is read at run time and the bound is counted in bytes). A request that would
//! pass the bound, or that the kernel refuses, is refused whole: the buffer works unlocked and
//! `framebind_text::locked_memory` reads `Partial`. Nothing panics, and nothing is logged per
//! call; `install` writes one line with the limit.
//!
//! Pointers can carry a tag in their top byte: on arm64 Android tags heap pointers, and with
//! MTE scudo puts a random tag in bits 56 to 59 of each allocation, so two buffers on one page
//! can hold different tags. The page numbers are counted on the address without its top byte
//! (`strip_tag`); otherwise one physical page would be several keys, and the drop of one
//! buffer would `munlock` a page another live secret still sits on. The kernel calls get the
//! page-aligned untagged address, which is what the kernel makes of any tagged one.
//!
//! This module holds one lock, the book's, and takes no other while holding it. Every
//! syscall runs under it, the `munlock` that follows a count reaching zero included, so the
//! book and the kernel's state change together.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_text::PageLock;

#[cfg(any(target_os = "android", target_vendor = "apple", target_os = "linux"))]
mod posix;
#[cfg(any(target_os = "android", target_vendor = "apple", target_os = "linux"))]
pub use posix::{Constants, PosixKernel, install, page_size_and_limit};
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{Installed, WindowsKernel, install};

/// The most pages the host keeps locked at once, however high `RLIMIT_MEMLOCK` is set. A
/// request past it is refused whole and the buffer works unlocked.
pub(crate) const MAX_LOCKED_PAGES: usize = 64;

/// The bytes the Windows page lock may hold: `MAX_LOCKED_PAGES` pages of `page_size` once the
/// working set was raised by as much, else 0, which refuses every lock.
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "the Windows page lock's limit, and its test")
)]
pub(crate) fn lockable_bytes(raised: bool, page_size: usize) -> u64 {
    if !raised {
        return 0;
    }
    (MAX_LOCKED_PAGES as u64).saturating_mul(page_size as u64)
}

/// What a limit of `limit_bytes` (`RLIMIT_MEMLOCK`'s soft value, or `u64::MAX` for none) comes
/// to in the log line: fixed words and a number, never an address.
pub fn limit_line(limit_bytes: u64) -> String {
    if limit_bytes == u64::MAX {
        return String::from("memlock_kib=unlimited");
    }
    format!("memlock_kib={}", limit_bytes / 1024)
}

/// The top byte of a 64-bit address, bits 56 to 63: where arm64 keeps a pointer's tag (top-byte
/// ignore, which Android's heap pointers use, and MTE's tag in bits 56 to 59). User addresses on
/// x86_64 have these bits clear, so the strip changes nothing there, and the same arithmetic
/// runs on every target the tests build for.
const TAG_BYTE_BITS: u32 = 8;

/// `address` without its tag byte; a 32-bit address has none and is returned as it is.
fn strip_tag(address: usize) -> usize {
    if usize::BITS == 64 {
        address & (usize::MAX >> TAG_BYTE_BITS)
    } else {
        address
    }
}

/// The count of locks on each page that is locked, and the bound on how many pages that is.
struct PageBook {
    page_size: usize,
    max_pages: usize,
    /// Page number to the count of ranges that cover it; a page is in the map while it is
    /// locked.
    counts: BTreeMap<usize, usize>,
}

impl PageBook {
    /// A book for pages of `page_size` bytes and a limit of `limit_bytes`: it holds at most
    /// the smaller of `MAX_LOCKED_PAGES` pages and as many whole pages as the limit covers.
    fn new(page_size: usize, limit_bytes: u64) -> PageBook {
        let page_size = page_size.max(1);
        let most_bytes = (MAX_LOCKED_PAGES as u64)
            .saturating_mul(page_size as u64)
            .min(limit_bytes);
        let max_pages = usize::try_from(most_bytes / page_size as u64).unwrap_or(MAX_LOCKED_PAGES);
        PageBook {
            page_size,
            max_pages,
            counts: BTreeMap::new(),
        }
    }

    #[cfg(test)]
    fn pages_held(&self) -> usize {
        self.counts.len()
    }

    /// The page numbers `start..start + len` touches, counted on the untagged address; `None`
    /// for an empty range or one that wraps around the address space.
    fn pages_of(&self, start: usize, len: usize) -> Option<Range<usize>> {
        // A wrap is judged on the address as given, before the tag is dropped.
        start.checked_add(len)?;
        let start = strip_tag(start);
        let end = start.checked_add(len)?;
        if len == 0 {
            return None;
        }
        Some(start / self.page_size..(end - 1) / self.page_size + 1)
    }

    /// The bytes from the start of the first page to the end of the last page of the range.
    fn span_of(&self, start: usize, len: usize) -> Option<(usize, usize)> {
        let pages = self.pages_of(start, len)?;
        Some((pages.start * self.page_size, pages.len() * self.page_size))
    }

    /// Counts one lock on each page of the range. False, with nothing changed, when the range
    /// is empty or wraps, or when the pages it newly locks would take the book past its bound.
    fn add(&mut self, start: usize, len: usize) -> bool {
        let Some(pages) = self.pages_of(start, len) else {
            return false;
        };
        let new_pages = pages
            .clone()
            .filter(|page| !self.counts.contains_key(page))
            .count();
        if self.counts.len() + new_pages > self.max_pages {
            return false;
        }
        for page in pages {
            *self.counts.entry(page).or_insert(0) += 1;
        }
        true
    }

    /// Takes one lock off each page of the range and returns the byte ranges of the runs of
    /// pages whose count reached zero, which the caller unlocks. Pages the book does not hold
    /// are left alone.
    fn remove(&mut self, start: usize, len: usize) -> Vec<Range<usize>> {
        let Some(pages) = self.pages_of(start, len) else {
            return Vec::new();
        };
        let mut freed: Vec<Range<usize>> = Vec::new();
        for page in pages {
            let Some(count) = self.counts.get_mut(&page) else {
                continue;
            };
            *count -= 1;
            if *count > 0 {
                continue;
            }
            self.counts.remove(&page);
            let bytes = page * self.page_size..(page + 1) * self.page_size;
            match freed.last_mut() {
                Some(run) if run.end == bytes.start => run.end = bytes.end,
                _ => freed.push(bytes),
            }
        }
        freed
    }
}

/// The two kernel calls the lock makes, so tests stand in for the kernel.
pub trait Kernel: Send + Sync {
    /// Locks every page of `start..start + len` (page aligned); false when the kernel refuses.
    fn mlock(&self, start: usize, len: usize) -> bool;
    /// Unlocks every page of `start..start + len` (page aligned).
    fn munlock(&self, start: usize, len: usize);
}

/// [`PageLock`] over a [`Kernel`]: the book and the kernel's state change together under one
/// lock, so two threads cannot interleave a count and its syscall.
pub struct PageLocks<K> {
    book: Mutex<PageBook>,
    kernel: K,
}

/// The book's lock. A poisoned one is taken as it is: nothing runs under it but the book's own
/// arithmetic and the kernel calls, which do not unwind, so a poisoned book is a consistent one.
fn lock(book: &Mutex<PageBook>) -> MutexGuard<'_, PageBook> {
    book.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<K: Kernel> PageLocks<K> {
    pub fn new(kernel: K, page_size: usize, limit_bytes: u64) -> PageLocks<K> {
        PageLocks {
            book: Mutex::new(PageBook::new(page_size, limit_bytes)),
            kernel,
        }
    }

    fn unlock_runs(&self, runs: Vec<Range<usize>>) {
        for run in runs {
            self.kernel.munlock(run.start, run.len());
        }
    }
}

impl<K: Kernel> PageLock for PageLocks<K> {
    fn lock(&self, start: usize, len: usize) -> bool {
        let mut book = lock(&self.book);
        let Some((first, bytes)) = book.span_of(start, len) else {
            return false;
        };
        if !book.add(start, len) {
            return false;
        }
        if self.kernel.mlock(first, bytes) {
            return true;
        }
        // The kernel may have locked some pages of the range before it refused. Give back the
        // pages this call added; a page another range already holds stays locked.
        self.unlock_runs(book.remove(start, len));
        false
    }

    fn unlock(&self, start: usize, len: usize) {
        // The guard lives to the end of the call: a page that reaches zero here could be locked
        // again by another thread before this `munlock`, which would then unlock a live secret.
        let mut book = lock(&self.book);
        let runs = book.remove(start, len);
        self.unlock_runs(runs);
        drop(book);
    }
}

#[cfg(test)]
mod tests;
