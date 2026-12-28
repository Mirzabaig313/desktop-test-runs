//! Keeps the process's memory out of core dumps, which would hold passwords and keys.
//!
//! `RLIMIT_CORE` is set to 0, which stops the kernel's core files and `systemd-coredump`. Ubuntu's
//! `apport` ignores that limit, so `/proc/self/coredump_filter` is also set to 0, which leaves
//! every mapping out of a dump.
//!
//! `prctl(PR_SET_DUMPABLE, 0)` is not used: the desktop portal could then no longer read
//! `/proc/<pid>/root` and would refuse the app. Other programs of the same user can therefore still
//! read the memory of the running process.
//!
//! Builds with debug assertions keep the system's settings, and so does an app with
//! `AppConfig::allow_core_dumps`. The app's config is read after dumps are turned off, so [`allow`]
//! restores them.

use std::sync::OnceLock;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

#[cfg(test)]
mod tests;

/// The kernel refused a step, so a crash may still write memory to disk.
pub(crate) const CORE_DUMPS_LINE: &str = "warning=CoreDumps";

/// Which mappings a dump contains, see `core(5)`.
const FILTER_PATH: &str = "/proc/self/coredump_filter";

/// The settings before [`turn_off`].
struct Before {
    limit: Rlimit,
    /// Hex, as the kernel prints it.
    filter: Option<String>,
}

static BEFORE: OnceLock<Before> = OnceLock::new();

/// Turns core dumps off for this process and its children. Logs [`CORE_DUMPS_LINE`] on failure.
pub(crate) fn turn_off(errors: &dyn Fn(&str)) {
    let before = BEFORE.get_or_init(|| Before {
        limit: getrlimit(Resource::Core),
        filter: std::fs::read_to_string(FILTER_PATH).ok(),
    });
    // The hard limit stays, or `allow` could not raise the soft one again.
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

/// Restores the settings from before [`turn_off`].
pub(crate) fn allow() {
    let Some(before) = BEFORE.get() else {
        return;
    };
    // A refusal here only means that there is no dump.
    let _ = setrlimit(Resource::Core, before.limit);
    if let Some(filter) = &before.filter {
        // The kernel prints the mask without a prefix but needs one to read it as hex.
        let _ = std::fs::write(FILTER_PATH, format!("0x{}", filter.trim()));
    }
}
