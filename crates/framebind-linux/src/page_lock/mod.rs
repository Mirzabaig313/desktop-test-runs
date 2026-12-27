//! Linux's page lock constants, for the kernel calls (`mlock`, `munlock`, `getrlimit`,
//! `sysconf`) and the lock of `framebind_host::page_lock`, shared with the Android and Apple
//! hosts. The values are glibc's on x86_64 and aarch64, the two Linux targets the workspace
//! builds for; alpha, mips and sparc have other values, and no target here builds for them.
//!
//! [`install`] is the host's first step after the panic hook, before the app is built, so every
//! secret buffer of the app asks for the lock.

use framebind_host::page_lock::Constants;

/// glibc's values: `RLIMIT_MEMLOCK` is 8 (`__RLIMIT_MEMLOCK = 8` in
/// `sysdeps/unix/sysv/linux/bits/resource.h`, which x86_64 and aarch64 do not override; the
/// kernel's `asm-generic/resource.h` gives the same); `_SC_PAGESIZE` is 30, the 31st entry of
/// the `sysconf` enum in `bits/confname.h`, none of whose entries before it has an explicit
/// value; `RLIM_INFINITY` is `((__rlim_t) -1)` in `bits/resource.h`, where `rlim_t` is
/// `unsigned long`, 64 bits on both targets.
pub(crate) const GLIBC: Constants = Constants {
    rlimit_memlock: 8,
    sc_pagesize: 30,
    rlim_infinity: u64::MAX,
};

/// Installs the page lock as the process's; its `memlock_kib=` line, with the limit the system
/// gives the process, goes to `info`.
pub(crate) fn install(info: &dyn Fn(&str)) {
    framebind_host::page_lock::install(&GLIBC, info);
}

#[cfg(test)]
mod tests;
