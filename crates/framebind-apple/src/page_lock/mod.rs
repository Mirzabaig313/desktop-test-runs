//! The Apple page lock: the constants of the macOS 27.0 SDK and the install. The kernel calls
//! (`mlock`, `munlock`, `getrlimit`, `sysconf`) and the lock itself are
//! `framebind_host::page_lock`'s, shared with the Android host.
//!
//! [`install`] writes one `memlock_kib=` line with the process's `RLIMIT_MEMLOCK` soft limit.

use framebind_host::page_lock::Constants;

/// Darwin's values, the same on iOS, Mac Catalyst and macOS: `RLIMIT_MEMLOCK` is 6 in the SDK's
/// `<sys/resource.h>`, `_SC_PAGESIZE` is 29 in `<unistd.h>`, and `RLIM_INFINITY` is
/// `((1 << 63) - 1)` in `<sys/resource.h>`.
pub(crate) const DARWIN: Constants = Constants {
    rlimit_memlock: 6,
    sc_pagesize: 29,
    rlim_infinity: (1 << 63) - 1,
};

/// Installs the host's page lock as the process's, once (see
/// `framebind_host::page_lock::install`). The create export calls it before the app is built, so
/// every secret buffer is locked.
#[cfg(not(test))]
pub(crate) fn install(info: &dyn Fn(&str)) {
    framebind_host::page_lock::install(&DARWIN, info);
}

#[cfg(test)]
mod tests;
