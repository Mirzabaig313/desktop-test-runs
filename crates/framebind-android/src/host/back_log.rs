//! The lab's log of system Back: each event with the app's answer, and each change of whether the
//! app wants Back. Fixed words and codes only.

use std::cell::Cell;

use framebind_host::host::{BACK_PROGRESS, Log};

pub(super) struct BackLog {
    log: Log,
    wanted: Cell<Option<bool>>,
}

impl BackLog {
    pub(super) fn new(log: Log) -> BackLog {
        BackLog {
            log,
            wanted: Cell::new(None),
        }
    }

    /// Progress events come many times a second and are left out.
    pub(super) fn event(&self, kind: i32, handled: bool) {
        if kind != BACK_PROGRESS {
            (self.log)(&format!("back kind={kind} handled={}", u8::from(handled)));
        }
    }

    /// Logs the answer to `can_go_back` when it changed.
    pub(super) fn wanted(&self, wanted: bool) {
        if self.wanted.replace(Some(wanted)) != Some(wanted) {
            (self.log)(&format!("back_wanted={}", u8::from(wanted)));
        }
    }
}
