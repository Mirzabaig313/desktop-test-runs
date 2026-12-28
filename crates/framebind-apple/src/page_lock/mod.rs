//! Darwin's constants for `framebind_host::page_lock`.

use framebind_host::page_lock::Constants;

/// The values of `<sys/resource.h>` and `<unistd.h>`, the same on iOS, Mac Catalyst and macOS.
pub(crate) const DARWIN: Constants = Constants {
    rlimit_memlock: 6,
    sc_pagesize: 29,
    rlim_infinity: (1 << 63) - 1,
};

/// Installs the process's page lock, once, and logs its limit as `memlock_kib=`. Has to run before
/// the app makes a secret buffer.
#[cfg(not(test))]
pub(crate) fn install(info: &dyn Fn(&str)) {
    framebind_host::page_lock::install(&DARWIN, info);
}

#[cfg(test)]
mod tests;
