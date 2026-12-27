//! The framework's warnings: conditions a widget or the core notices and cannot fix (a list
//! longer than its content can hold), queued for the host to log. On Android stderr goes
//! nowhere, so an `eprintln!` would be lost; the host drains these after each frame
//! ([`App::take_warnings`](crate::App::take_warnings)) and writes them to its log.
//!
//! A warning is a fixed kind name and a count, never text: what the app shows (a note, a
//! title, a field's text) can never reach the log through it.

use std::cell::RefCell;

use crate::reactive::extension;

/// More distinct kinds than this between two drains are counted under [`DROPPED`]: kinds are
/// names in code, so this never happens unless a caller makes them up.
const MAX_KINDS: usize = 32;

/// The kind that counts warnings past [`MAX_KINDS`].
pub(crate) const DROPPED: &str = "WarningsDropped";

/// The kind for plugin events dropped because the UI thread's inbox was full (see
/// [`MAX_PENDING_EVENTS`](crate::plugin::MAX_PENDING_EVENTS)); the count is how many.
pub(crate) const PLUGIN_EVENTS_DROPPED: &str = "PluginEventsDropped";

/// One kind of warning and how many times it happened since the last drain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Warning {
    /// What happened: a name fixed in code (`"ListRowsCut"`), never text from the app's data.
    pub kind: &'static str,
    /// How much of it: the kind says of what (rows cut off, say). Warnings of one kind
    /// between two drains add up, saturating at `u64::MAX`.
    pub count: u64,
}

impl Warning {
    /// `count` of `kind`, for a test to compare with.
    pub const fn new(kind: &'static str, count: u64) -> Warning {
        Warning { kind, count }
    }
}

/// The warnings not yet drained, one entry per kind.
#[derive(Default)]
pub(crate) struct Warnings {
    pending: RefCell<Vec<Warning>>,
}

impl Warnings {
    pub(crate) fn note(&self, kind: &'static str, count: u64) {
        let mut pending = self.pending.borrow_mut();
        if let Some(w) = pending.iter_mut().find(|w| w.kind == kind) {
            w.count = w.count.saturating_add(count);
            return;
        }
        if pending.len() + 1 < MAX_KINDS {
            pending.push(Warning { kind, count });
            return;
        }
        // The last slot is kept for the count of the rest.
        match pending.iter_mut().find(|w| w.kind == DROPPED) {
            Some(w) => w.count = w.count.saturating_add(1),
            None => pending.push(Warning {
                kind: DROPPED,
                count: 1,
            }),
        }
    }

    pub(crate) fn take(&self) -> Vec<Warning> {
        std::mem::take(&mut *self.pending.borrow_mut())
    }
}

pub(crate) fn warnings() -> std::rc::Rc<Warnings> {
    extension::<Warnings>()
}

/// Queues a warning of `kind` (a name fixed in code) for the host's log, adding `count` to
/// any of that kind not drained yet (saturating). For widgets and the core, in place of
/// `eprintln!`: carry counts in `count`, never text the app shows.
///
/// Up to 31 kinds are kept between two drains. Past that, each further call of a new kind
/// adds 1 to a `WarningsDropped` entry (whatever its `count`), which takes the 32nd place.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn warn(kind: &'static str, count: u64) {
    warnings().note(kind, count);
}

#[cfg(test)]
mod tests;
