//! The page lock's kernel calls for the platforms with POSIX `mlock`: bionic on Android, Darwin
//! on the iPhone and Mac Catalyst, and glibc on Linux. The calls and the `struct rlimit` are the
//! same on all three; three constants differ and come from the platform's crate, read from its
//! own headers.
//!
//! [`install`] writes one `memlock_kib=` line with the process's `RLIMIT_MEMLOCK` soft limit.

use std::ffi::{c_int, c_long, c_void};
use std::sync::OnceLock;

use super::{Kernel, PageLocks, limit_line};

const _: () = assert!(
    cfg!(target_pointer_width = "64"),
    "page_lock declares `struct rlimit` for 64-bit targets only"
);

/// The three values of the platform's headers that the calls need.
#[derive(Clone, Copy, Debug)]
pub struct Constants {
    /// `RLIMIT_MEMLOCK`: 8 in the NDK's `asm-generic/resource.h`, 6 in Darwin's
    /// `<sys/resource.h>`, 8 in glibc's `bits/resource.h`.
    pub rlimit_memlock: c_int,
    /// `_SC_PAGESIZE`: 0x0027 in the NDK's `bits/sysconf.h`, 29 in Darwin's `<unistd.h>`, 30 in
    /// glibc's `bits/confname.h`.
    pub sc_pagesize: c_int,
    /// `RLIM_INFINITY`: `~0UL` in the NDK, `(1 << 63) - 1` in Darwin's `<sys/resource.h>`,
    /// `((__rlim_t) -1)` in glibc's `bits/resource.h`.
    pub rlim_infinity: u64,
}

/// `struct rlimit` of a 64-bit target: two `rlim_t`, which are 64 bits on bionic and glibc
/// (`unsigned long`) and on Darwin (`__uint64_t`).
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
        // SAFETY: `mlock` reads and writes no byte of this process: it asks the kernel to keep
        // the pages of a range resident, and it reports a range that is not fully mapped as an
        // error (`ENOMEM`), so any address and length are acceptable. The address is only a
        // number turned back into a pointer; it is never dereferenced.
        unsafe { mlock(std::ptr::with_exposed_provenance(start), len) == 0 }
    }

    fn munlock(&self, start: usize, len: usize) {
        // SAFETY: as for `mlock`: `munlock` touches no byte of this process and takes any range,
        // and the address is never dereferenced. The result is ignored: it reports `ENOMEM` for a
        // range that is not fully mapped, and nothing could be done about it.
        let _ = unsafe { munlock(std::ptr::with_exposed_provenance(start), len) };
    }
}

/// The page size, and `RLIMIT_MEMLOCK`'s soft limit in bytes (`u64::MAX` for none). A call that
/// fails gives 4 KiB and a limit of 0, which refuses every lock.
pub fn page_size_and_limit(constants: &Constants) -> (usize, u64) {
    // SAFETY: `sysconf` takes an integer and reads nothing of this process.
    let page = unsafe { sysconf(constants.sc_pagesize) };
    let page = usize::try_from(page)
        .ok()
        .filter(|&p| p > 0)
        .unwrap_or(4096);
    let mut limit = Rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a live `Rlimit` of the layout `getrlimit` writes (two `rlim_t` on a
    // 64-bit target, checked above), and the call writes only that struct.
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

/// Installs the host's page lock as the process's, once: the first call reads the page size and
/// the limit, writes the one `memlock_kib=` line to `info`, and installs; later calls change
/// nothing. The create entry calls it before the app is built, so every secret buffer is locked.
pub fn install(constants: &Constants, info: &dyn Fn(&str)) {
    static LOCKS: OnceLock<PageLocks<PosixKernel>> = OnceLock::new();
    let mut first = false;
    let locks = LOCKS.get_or_init(|| {
        first = true;
        let (page, limit) = page_size_and_limit(constants);
        info(&limit_line(limit));
        PageLocks::new(PosixKernel, page, limit)
    });
    if first {
        // Another crate's lock installed first would stay; this one then only sits unused.
        framebind_text::install_page_lock(locks);
    }
}
