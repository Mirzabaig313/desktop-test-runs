//! Keeps the pages of secret buffers in RAM with `mlock`, so that the system never swaps them out.
//! Implements [`framebind_text::PageLock`].
//!
//! `mlock` does not nest: one `munlock` unlocks a page for every buffer on it. So the locks on each
//! page are counted, and a page is unlocked only at zero. One lock covers the count and the system
//! calls, so they cannot get out of step.
//!
//! At most `MAX_LOCKED_PAGES` pages are locked, and no more than `RLIMIT_MEMLOCK` allows (64 KiB on
//! Android). A request past that is refused whole: the buffer works unlocked, and
//! `framebind_text::locked_memory` reads `Partial`.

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

/// The most pages locked at once, however high the system's limit is.
pub(crate) const MAX_LOCKED_PAGES: usize = 64;

/// The bytes that may be locked on Windows, where the working set has to be raised first.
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

/// The log line for a limit in bytes, `u64::MAX` for none.
pub fn limit_line(limit_bytes: u64) -> String {
    if limit_bytes == u64::MAX {
        return String::from("memlock_kib=unlimited");
    }
    format!("memlock_kib={}", limit_bytes / 1024)
}

/// The size of the tag that arm64 can keep in a pointer's top byte.
const TAG_BYTE_BITS: u32 = 8;

/// Two buffers on one page can have different tags (MTE), and must count as the same page.
fn strip_tag(address: usize) -> usize {
    if usize::BITS == 64 {
        address & (usize::MAX >> TAG_BYTE_BITS)
    } else {
        address
    }
}

/// Counts the locks on each locked page.
struct PageBook {
    page_size: usize,
    max_pages: usize,
    /// Only pages that are locked.
    counts: BTreeMap<usize, usize>,
}

impl PageBook {
    /// Holds at most [`MAX_LOCKED_PAGES`], or as many whole pages as `limit_bytes` covers.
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

    /// The pages that the range touches. `None` if it is empty or wraps around the address space.
    fn pages_of(&self, start: usize, len: usize) -> Option<Range<usize>> {
        // Checked with the tag, before it is dropped.
        start.checked_add(len)?;
        let start = strip_tag(start);
        let end = start.checked_add(len)?;
        if len == 0 {
            return None;
        }
        Some(start / self.page_size..(end - 1) / self.page_size + 1)
    }

    /// The start and length of the range, extended to whole pages.
    fn span_of(&self, start: usize, len: usize) -> Option<(usize, usize)> {
        let pages = self.pages_of(start, len)?;
        Some((pages.start * self.page_size, pages.len() * self.page_size))
    }

    /// Counts a lock on each page of the range. Returns false and changes nothing if the range is
    /// invalid or would exceed the limit.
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

    /// Removes a lock from each page of the range. Returns the byte ranges of the pages that nobody
    /// uses any more, for the caller to unlock.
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

/// The system calls of the lock. Tests fake them.
pub trait Kernel: Send + Sync {
    /// Locks a page-aligned range. False if the kernel refuses.
    fn mlock(&self, start: usize, len: usize) -> bool;
    /// Unlocks a page-aligned range.
    fn munlock(&self, start: usize, len: usize);
}

/// A [`PageLock`] over a [`Kernel`].
pub struct PageLocks<K> {
    book: Mutex<PageBook>,
    kernel: K,
}

/// A poisoned lock is safe to use: nothing that runs under it unwinds.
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
        // The kernel may have locked some of the pages before it refused. Pages that another range
        // uses stay locked.
        self.unlock_runs(book.remove(start, len));
        false
    }

    fn unlock(&self, start: usize, len: usize) {
        // Held until after `munlock`. Otherwise another thread could lock a page again in between,
        // and this call would unlock its secret.
        let mut book = lock(&self.book);
        let runs = book.remove(start, len);
        self.unlock_runs(runs);
        drop(book);
    }
}

#[cfg(test)]
mod tests;
