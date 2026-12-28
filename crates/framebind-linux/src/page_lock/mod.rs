//! glibc's constants for `framebind_host::page_lock`, for x86_64 and aarch64. Alpha, MIPS and SPARC
//! have other values.

use framebind_host::page_lock::Constants;

/// `RLIMIT_MEMLOCK` and `RLIM_INFINITY` are in `bits/resource.h`, `_SC_PAGESIZE` in
/// `bits/confname.h`.
pub(crate) const GLIBC: Constants = Constants {
    rlimit_memlock: 8,
    sc_pagesize: 30,
    rlim_infinity: u64::MAX,
};

/// Installs the process's page lock. `info` gets a `memlock_kib=` line with the system's limit.
pub(crate) fn install(info: &dyn Fn(&str)) {
    framebind_host::page_lock::install(&GLIBC, info);
}

#[cfg(test)]
mod tests;
