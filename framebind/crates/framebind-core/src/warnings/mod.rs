//! Warnings about conditions that a widget or the core cannot fix. They are queued for the host to
//! log ([`App::take_warnings`](crate::App::take_warnings)), because stderr goes nowhere on Android.
//!
//! A warning is a fixed name and a count, so no text of the app can reach the log.

use std::cell::RefCell;

use crate::reactive::extension;

/// Bounds the queue. Past it, warnings count under [`DROPPED`].
const MAX_KINDS: usize = 32;

pub(crate) const DROPPED: &str = "WarningsDropped";

/// Plugin events dropped because the inbox was full (see
/// [`MAX_PENDING_EVENTS`](crate::plugin::MAX_PENDING_EVENTS)).
pub(crate) const PLUGIN_EVENTS_DROPPED: &str = "PluginEventsDropped";

/// A kind of warning and how often it happened since the host last took the warnings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Warning {
    /// A name fixed in code, such as `"ListRowsCut"`.
    pub kind: &'static str,
    /// How many: the kind says of what. Warnings of one kind add up, saturating.
    pub count: u64,
}

impl Warning {
    /// A warning to compare with in a test.
    pub const fn new(kind: &'static str, count: u64) -> Warning {
        Warning { kind, count }
    }
}

/// One entry per kind.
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
        // The last slot is for [`DROPPED`].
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

/// Queues a warning for the host's log. `count` is added to a warning of the same `kind` that is
/// still queued. Use a name fixed in code for `kind`, never text the app shows.
///
/// At most 31 kinds are kept. Each call with a further kind adds 1 to a `WarningsDropped` warning.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn warn(kind: &'static str, count: u64) {
    warnings().note(kind, count);
}

#[cfg(test)]
mod tests;
