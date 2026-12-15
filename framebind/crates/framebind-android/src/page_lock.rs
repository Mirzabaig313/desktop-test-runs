//! Android's page lock: the constants of the NDK's headers and the install. The kernel calls
//! (`mlock`, `munlock`, `getrlimit`, `sysconf`) and the lock itself are
//! `framebind_host::page_lock`'s, shared with the Apple host.
//!
//! [`install`] writes one `memlock_kib=` line with the process's `RLIMIT_MEMLOCK` soft limit.

use framebind_host::page_lock::Constants;

/// Bionic's values: `RLIMIT_MEMLOCK` is 8 in the NDK's `asm-generic/resource.h`, the same on
/// aarch64 and x86_64; `_SC_PAGESIZE` is 0x0027 in `bits/sysconf.h`; `RLIM_INFINITY` is `~0UL` in
/// `asm-generic/resource.h`.
const BIONIC: Constants = Constants {
    rlimit_memlock: 8,
    sc_pagesize: 0x0027,
    rlim_infinity: u64::MAX,
};

/// Installs the host's page lock as the process's, once (see
/// `framebind_host::page_lock::install`). `nativeCreate` calls it before the app is built, so
/// every secret buffer is locked.
pub(crate) fn install() {
    framebind_host::page_lock::install(&BIONIC, &crate::logcat::info);
}
