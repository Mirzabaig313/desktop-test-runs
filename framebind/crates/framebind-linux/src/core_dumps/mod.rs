//! Whether a crash may write the process's memory to disk: a core dump holds whatever the app
//! has in memory, passwords and keys among them, stays after the app is gone, and other programs
//! of the user can read it.
//!
//! A release build turns dumps off first thing ([`turn_off`]), before the app is built:
//!
//! - `RLIMIT_CORE` is 0. The kernel writes no core file, and `systemd-coredump`, which gets the
//!   dump through a pipe whatever the limit, keeps nothing of it (its `save_external_coredump`,
//!   read in v257);
//! - `/proc/self/coredump_filter` is 0, so the kernel leaves every mapping out of a dump. That is
//!   for a handler that ignores the limit: Ubuntu's `apport` puts the piped dump into its crash
//!   report either way (`process_crash_from_kernel`, read 2026-12-27).
//!
//! Not `prctl(PR_SET_DUMPABLE, 0)`, which would also keep the user's other programs from reading
//! the live process: the desktop portal opens `/proc/<pid>/root` to learn who calls it, the kernel
//! gives a process that is not dumpable to root there, and the portal then refuses the caller. The
//! file picker, the live updates, the connectivity and the system's settings would stop working.
//! So a program of the same user can read this process's memory while it runs.
//!
//! A build with debug assertions leaves the system's settings alone, for the debugger, and so does
//! an app that asked for dumps (`AppConfig::allow_core_dumps`): the config comes only after the
//! first step, so what the system had is set again then ([`allow`]).

use std::sync::OnceLock;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

#[cfg(test)]
mod tests;

/// The kernel refused a step: a crash may leave memory on disk.
pub(crate) const CORE_DUMPS_LINE: &str = "warning=CoreDumps";

/// Which mappings a dump has, as a mask of the kernel's (`core(5)`).
const FILTER_PATH: &str = "/proc/self/coredump_filter";

/// What the system had before [`turn_off`].
struct Before {
    limit: Rlimit,
    /// The mask in hex as the kernel prints it; `None` where it cannot be read.
    filter: Option<String>,
}

static BEFORE: OnceLock<Before> = OnceLock::new();

/// Turns core dumps off for this process and those it starts; a refusal writes
/// [`CORE_DUMPS_LINE`] to `errors`.
pub(crate) fn turn_off(errors: &dyn Fn(&str)) {
    let before = BEFORE.get_or_init(|| Before {
        limit: getrlimit(Resource::Core),
        filter: std::fs::read_to_string(FILTER_PATH).ok(),
    });
    // The hard limit stays, so that `allow` can go back to the soft one.
    let none = Rlimit {
        current: Some(0),
        maximum: before.limit.maximum,
    };
    let limited = setrlimit(Resource::Core, none).is_ok();
    let filtered = std::fs::write(FILTER_PATH, "0").is_ok();
    if !(limited && filtered) {
        errors(CORE_DUMPS_LINE);
    }
}

/// Sets again what the system had before [`turn_off`]; nothing without it.
pub(crate) fn allow() {
    let Some(before) = BEFORE.get() else {
        return;
    };
    // The app asked for dumps to look into a crash: a refusal shows as no dump.
    let _ = setrlimit(Resource::Core, before.limit);
    if let Some(filter) = &before.filter {
        // Printed in hex with no prefix, and read back by C's rules for a number.
        let _ = std::fs::write(FILTER_PATH, format!("0x{}", filter.trim()));
    }
}
