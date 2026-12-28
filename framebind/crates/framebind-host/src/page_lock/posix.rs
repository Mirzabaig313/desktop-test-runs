//! The page lock with POSIX `mlock`, for Android, Apple's systems and Linux. The constants differ
//! between them and come from the platform's crate.

use std::ffi::{c_int, c_long, c_void};
use std::sync::OnceLock;
#[cfg(test)]
use std::sync::{Mutex, PoisonError};

use super::{Kernel, PageLocks, limit_line};

const _: () = assert!(
    cfg!(target_pointer_width = "64"),
    "page_lock declares `struct rlimit` for 64-bit targets only"
);

/// Constants from the platform's headers.
#[derive(Clone, Copy, Debug)]
pub struct Constants {
    /// `RLIMIT_MEMLOCK`: 8 in the NDK and glibc, 6 on Apple's systems.
    pub rlimit_memlock: c_int,
    /// `_SC_PAGESIZE`: 0x27 in the NDK, 29 on Apple's systems, 30 in glibc.
    pub sc_pagesize: c_int,
    /// `RLIM_INFINITY`: `~0UL` in the NDK and glibc, `(1 << 63) - 1` on Apple's systems.
    pub rlim_infinity: u64,
}

/// `struct rlimit` on a 64-bit target: two 64-bit `rlim_t`.
#[repr(C)]
struct Rlimit {
    rlim_cur: u64,
    rlim_max: u64,
}

unsafe extern "C" {
    /// `int mlock(const void *addr, size_t len)`.
    fn mlock(addr: *const c_void, len: usize) -> c_int;
    /// `int munlock(const void *addr, size_t len)`.
    fn munlock(addr: *const c_void, len: usize) -> c_int;
    /// `int getrlimit(int resource, struct rlimit *rlp)`.
    fn getrlimit(resource: c_int, limit: *mut Rlimit) -> c_int;
    /// `long sysconf(int name)`.
    fn sysconf(name: c_int) -> c_long;
}

/// The kernel's `mlock` and `munlock`.
pub struct PosixKernel;

impl Kernel for PosixKernel {
    fn mlock(&self, start: usize, len: usize) -> bool {
        // SAFETY: `mlock` accesses no memory of this process and reports an unmapped range as an
        // error, so any address is allowed.
        unsafe { mlock(std::ptr::with_exposed_provenance(start), len) == 0 }
    }

    fn munlock(&self, start: usize, len: usize) {
        // SAFETY: as for `mlock`. An error cannot be handled in a useful way, so it is ignored.
        let _ = unsafe { munlock(std::ptr::with_exposed_provenance(start), len) };
    }
}

/// The page size and `RLIMIT_MEMLOCK`'s soft limit in bytes, `u64::MAX` for none. If a call fails:
/// 4 KiB, and a limit of 0, which refuses every lock.
pub fn page_size_and_limit(constants: &Constants) -> (usize, u64) {
    // SAFETY: `sysconf` takes an integer and accesses no memory of this process.
    let page = unsafe { sysconf(constants.sc_pagesize) };
    let page = usize::try_from(page)
        .ok()
        .filter(|&p| p > 0)
        .unwrap_or(4096);
    let mut limit = Rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is live and has the layout that `getrlimit` writes on a 64-bit target.
    let read = unsafe { getrlimit(constants.rlimit_memlock, &raw mut limit) };
    let soft = if read == 0 { limit.rlim_cur } else { 0 };
    (
        page,
        if soft == constants.rlim_infinity {
            u64::MAX
        } else {
            soft
        },
    )
}

/// What the next [`install`] of a test does between the making of the lock and its installation.
#[cfg(test)]
pub(super) static BEFORE_INSTALL: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

#[cfg(test)]
fn run_before_install() {
    let step = BEFORE_INSTALL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(step) = step {
        step();
    }
}

/// Installs the page lock for the process and logs the limit to `info`. Only the first call has an
/// effect, and every call returns with the lock in place. Call it before the app is built, so that
/// every secret buffer is locked.
pub fn install(constants: &Constants, info: &dyn Fn(&str)) {
    static LOCKS: OnceLock<PageLocks<PosixKernel>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| {
        let (page, limit) = page_size_and_limit(constants);
        info(&limit_line(limit));
        PageLocks::new(PosixKernel, page, limit)
    });
    #[cfg(test)]
    run_before_install();
    // Every caller does this, so that none returns before a lock is there. Keeps a lock that was
    // installed first.
    framebind_text::install_page_lock(locks);
}
