//! The page lock's kernel calls on Windows: `VirtualLock` and `VirtualUnlock` (desktop spec
//! §14.3). A page is locked once however often it is asked, and `VirtualUnlock` of a page that is
//! not locked fails, so the book's count (`PageBook`) holds as it does for `mlock`: a page is
//! unlocked only when its count reaches zero.
//!
//! Windows bounds the locked pages by the process's minimum working set (about 200 KB by
//! default, less what the process uses). [`install`] raises the minimum and the maximum by
//! `MAX_LOCKED_PAGES` pages once, and the book's limit is that raise; when Windows refuses the
//! raise the limit is 0, every lock is refused, and the buffers work unlocked. It writes one
//! `memlock_kib=` line with the limit.

use std::sync::OnceLock;

use windows::Win32::System::Memory::{VirtualLock, VirtualUnlock};
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize,
};

use super::{Kernel, MAX_LOCKED_PAGES, PageLocks, limit_line, lockable_bytes};

/// Windows' `VirtualLock` and `VirtualUnlock`.
pub struct WindowsKernel;

impl Kernel for WindowsKernel {
    fn mlock(&self, start: usize, len: usize) -> bool {
        // SAFETY: `VirtualLock` reads and writes no byte of this process: it asks Windows to keep
        // the pages of a range in the working set, and refuses a range that is not committed
        // memory of this process. The address is only a number turned back into a pointer; it is
        // never dereferenced.
        unsafe { VirtualLock(std::ptr::with_exposed_provenance(start), len) }.is_ok()
    }

    fn munlock(&self, start: usize, len: usize) {
        // SAFETY: as for `mlock`. The result is ignored: a range Windows did not lock is refused,
        // and nothing could be done about it.
        let _ = unsafe { VirtualUnlock(std::ptr::with_exposed_provenance(start), len) };
    }
}

/// The page size, and the bytes the book may lock: the raise of the working set, or 0 when
/// Windows refused it. It raises the working set, so [`install`] calls it once.
fn page_size_and_limit() -> (usize, u64) {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: `info` is a live `SYSTEM_INFO`, the one record the call writes.
    unsafe { GetSystemInfo(&raw mut info) };
    let page = usize::try_from(info.dwPageSize)
        .ok()
        .filter(|&page| page > 0)
        .unwrap_or(4096);
    (page, lockable_bytes(raise_working_set(page), page))
}

/// Raises the process's minimum working set, and its maximum when it would fall below, by
/// `MAX_LOCKED_PAGES` pages; false when Windows refuses either call.
fn raise_working_set(page: usize) -> bool {
    let Some(more) = MAX_LOCKED_PAGES.checked_mul(page) else {
        return false;
    };
    let (mut minimum, mut maximum) = (0usize, 0usize);
    // SAFETY: the pseudo handle of this process needs no closing; the two numbers outlive the
    // call, which writes only them.
    let read = unsafe {
        GetProcessWorkingSetSize(GetCurrentProcess(), &raw mut minimum, &raw mut maximum)
    };
    if read.is_err() {
        return false;
    }
    let Some(new_minimum) = minimum.checked_add(more) else {
        return false;
    };
    let new_maximum = maximum.max(new_minimum.saturating_add(more));
    // SAFETY: as above; the call takes two numbers.
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), new_minimum, new_maximum) }.is_ok()
}

/// The page size and the limit [`install`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The page size in bytes.
    pub page_size: usize,
    /// The bytes the lock may hold: 0 when Windows refused the raise.
    pub limit_bytes: u64,
}

/// Installs the host's page lock as the process's, once: the first call raises the working set,
/// writes the one `memlock_kib=` line to `info`, and installs; later calls change nothing and
/// write nothing. Every call returns what the first found. The Windows host calls it at start,
/// before the app is built, so every secret buffer is locked.
pub fn install(info: &dyn Fn(&str)) -> Installed {
    static LOCKS: OnceLock<(PageLocks<WindowsKernel>, Installed)> = OnceLock::new();
    let mut first = false;
    let (locks, installed) = LOCKS.get_or_init(|| {
        first = true;
        let (page_size, limit_bytes) = page_size_and_limit();
        info(&limit_line(limit_bytes));
        let installed = Installed {
            page_size,
            limit_bytes,
        };
        (
            PageLocks::new(WindowsKernel, page_size, limit_bytes),
            installed,
        )
    });
    if first {
        framebind_text::install_page_lock(locks);
    }
    *installed
}
