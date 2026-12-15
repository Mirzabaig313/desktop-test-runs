//! Linux's page lock constants, for the kernel calls (`mlock`, `munlock`, `getrlimit`,
//! `sysconf`) and the lock of `framebind_host::page_lock`, shared with the Android and Apple
//! hosts. The values are glibc's on x86_64 and aarch64, the two Linux targets the workspace
//! builds for; alpha, mips and sparc have other values, and no target here builds for them.
//!
//! The host does not install the page lock today: its event loop is empty, so no secret
//! buffer exists before it returns.

use framebind_host::page_lock::Constants;

/// glibc's values: `RLIMIT_MEMLOCK` is 8 (`__RLIMIT_MEMLOCK = 8` in
/// `sysdeps/unix/sysv/linux/bits/resource.h`, which x86_64 and aarch64 do not override; the
/// kernel's `asm-generic/resource.h` gives the same); `_SC_PAGESIZE` is 30, the 31st entry of
/// the `sysconf` enum in `bits/confname.h`, none of whose entries before it has an explicit
/// value; `RLIM_INFINITY` is `((__rlim_t) -1)` in `bits/resource.h`, where `rlim_t` is
/// `unsigned long`, 64 bits on both targets.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no caller outside the tests: the host does not install the page lock today"
    )
)]
pub(crate) const GLIBC: Constants = Constants {
    rlimit_memlock: 8,
    sc_pagesize: 30,
    rlim_infinity: u64::MAX,
};

#[cfg(test)]
mod tests;
