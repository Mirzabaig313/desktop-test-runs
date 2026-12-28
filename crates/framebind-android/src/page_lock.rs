//! Installs `framebind_host::page_lock` with Android's constants.

use framebind_host::page_lock::Constants;

/// From the NDK's `asm-generic/resource.h` and `bits/sysconf.h`, the same on aarch64 and x86_64.
const BIONIC: Constants = Constants {
    rlimit_memlock: 8,
    sc_pagesize: 0x0027,
    rlim_infinity: u64::MAX,
};

/// Locks the pages of secret buffers from now on, and logs the process's limit as `memlock_kib=`.
/// Call it before the app is built.
pub(crate) fn install() {
    framebind_host::page_lock::install(&BIONIC, &crate::logcat::info);
}
