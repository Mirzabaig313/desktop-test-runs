//! The page lock with `VirtualLock`.
//!
//! Windows limits locked pages by the process's minimum working set. [`install`] raises it once by
//! `MAX_LOCKED_PAGES` pages. If Windows refuses, every lock is refused and the buffers work
//! unlocked.

use std::sync::OnceLock;

use windows::Win32::System::Memory::{VirtualLock, VirtualUnlock};
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize,
};

use super::{Kernel, MAX_LOCKED_PAGES, PageLocks, limit_line, lockable_bytes};

/// `VirtualLock` and `VirtualUnlock`.
pub struct WindowsKernel;

impl Kernel for WindowsKernel {
    fn mlock(&self, start: usize, len: usize) -> bool {
        // SAFETY: `VirtualLock` accesses no memory of this process and refuses a range that is not
        // committed, so any address is allowed.
        unsafe { VirtualLock(std::ptr::with_exposed_provenance(start), len) }.is_ok()
    }

    fn munlock(&self, start: usize, len: usize) {
        // SAFETY: as for `mlock`. An error cannot be handled in a useful way, so it is ignored.
        let _ = unsafe { VirtualUnlock(std::ptr::with_exposed_provenance(start), len) };
    }
}

/// The page size and the bytes that may be locked. It raises the working set, so call it once.
fn page_size_and_limit() -> (usize, u64) {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: `info` is live, and the call writes nothing else.
    unsafe { GetSystemInfo(&raw mut info) };
    let page = usize::try_from(info.dwPageSize)
        .ok()
        .filter(|&page| page > 0)
        .unwrap_or(4096);
    (page, lockable_bytes(raise_working_set(page), page))
}

/// Raises the minimum working set, and the maximum if needed, by `MAX_LOCKED_PAGES` pages. False if
/// Windows refuses.
fn raise_working_set(page: usize) -> bool {
    let Some(more) = MAX_LOCKED_PAGES.checked_mul(page) else {
        return false;
    };
    let (mut minimum, mut maximum) = (0usize, 0usize);
    // SAFETY: the pseudo handle needs no closing, and the call writes only the two numbers.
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
    // SAFETY: as above. The call takes two numbers.
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), new_minimum, new_maximum) }.is_ok()
}

/// The result of [`install`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The page size in bytes.
    pub page_size: usize,
    /// The most bytes that can be locked. 0 if Windows refused to raise the working set.
    pub limit_bytes: u64,
}

/// Installs the page lock for the process and logs the limit to `info`. Only the first call has an
/// effect, and every call returns its result, with the lock in place. Call it before the app is
/// built, so that every secret buffer is locked.
pub fn install(info: &dyn Fn(&str)) -> Installed {
    static LOCKS: OnceLock<(PageLocks<WindowsKernel>, Installed)> = OnceLock::new();
    let (locks, installed) = LOCKS.get_or_init(|| {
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
    // By every caller, so that none returns before a lock is there; the first one stays.
    framebind_text::install_page_lock(locks);
    *installed
}
