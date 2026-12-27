//! The lab's log of system Back: what each back event got as its answer, and each change of the
//! answer `HostActivity` registers its back callback by. With the times logcat adds, the two show
//! whether a Back that left the app reached Rust at all, and whether the callback was registered
//! then. Fixed words and codes only, never anything of the app's.

use std::cell::Cell;

use framebind_host::host::{BACK_PROGRESS, Log};

/// Writes the lab's back lines to the host's log.
pub(super) struct BackLog {
    log: Log,
    /// The last answer to `can_go_back` that was logged.
    wanted: Cell<Option<bool>>,
}

impl BackLog {
    pub(super) fn new(log: Log) -> BackLog {
        BackLog {
            log,
            wanted: Cell::new(None),
        }
    }

    /// One back event of `kind` (a `BACK_*` code) and the app's answer. A gesture's progress
    /// comes many times a second and says nothing here, so it is left out.
    pub(super) fn event(&self, kind: i32, handled: bool) {
        if kind != BACK_PROGRESS {
            (self.log)(&format!("back kind={kind} handled={}", u8::from(handled)));
        }
    }

    /// The answer to `can_go_back`, logged when it is not the last one.
    pub(super) fn wanted(&self, wanted: bool) {
        if self.wanted.replace(Some(wanted)) != Some(wanted) {
            (self.log)(&format!("back_wanted={}", u8::from(wanted)));
        }
    }
}
