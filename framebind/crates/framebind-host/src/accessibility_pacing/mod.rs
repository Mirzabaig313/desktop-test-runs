//! How often changes of the app's accessibility tree reach the platform's screen reader
//! ([`Pacing`]), and the queue of events to raise ([`PendingEvents`]). Used on the UI thread only.

use std::collections::VecDeque;
use std::fmt;

use framebind_core::AccessibilityChange;

/// Android's default from `ViewConfiguration.getSendRecurringAccessibilityEventsInterval()`, in
/// milliseconds. The method is a hidden API that apps may not call.
pub const DEFAULT_INTERVAL_MS: i64 = 100;
/// The longest interval accepted from the platform, in milliseconds. A screen reader would lag too
/// far behind with a longer one.
pub const MAX_INTERVAL_MS: i64 = 1_000;

/// The most event batches that wait. The oldest are dropped first. That can cost an announcement,
/// but never the tree, which the screen reader reads from the adapter.
pub const MAX_PENDING: usize = 64;

/// Decides when changes of the tree go to the platform's adapter.
///
/// An [urgent](AccessibilityChange::Urgent) change goes at once. A
/// [routine](AccessibilityChange::Routine) one, such as a scroll or an animation, goes at most once
/// per interval, with the last one at [`Pacing::deadline_ns`]. Nothing is held back while no
/// service has asked for a tree.
#[derive(Debug)]
pub struct Pacing {
    interval_ns: i64,
    last_sent_ns: Option<i64>,
    /// Wraps.
    built: u32,
    /// The adapter has asked for a tree.
    active: bool,
}

impl Default for Pacing {
    fn default() -> Pacing {
        Pacing {
            interval_ns: DEFAULT_INTERVAL_MS * 1_000_000,
            last_sent_ns: None,
            built: 0,
            active: false,
        }
    }
}

impl Pacing {
    /// Sets the interval between routine changes. 0 sends every change at once. A value outside 0
    /// to [`MAX_INTERVAL_MS`] selects [`DEFAULT_INTERVAL_MS`].
    pub fn set_interval_ms(&mut self, ms: i64) {
        let ms = if (0..=MAX_INTERVAL_MS).contains(&ms) {
            ms
        } else {
            DEFAULT_INTERVAL_MS
        };
        self.interval_ns = ms * 1_000_000;
    }

    /// The interval between routine changes, in ns.
    pub fn interval_ns(&self) -> i64 {
        self.interval_ns
    }

    /// Counts a tree built for the adapter, and marks the adapter as active.
    pub fn tree_built(&mut self) {
        self.built = self.built.wrapping_add(1);
        self.active = true;
    }

    /// How many trees were built. Wraps.
    pub fn trees_built(&self) -> u32 {
        self.built
    }

    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Whether to send a change now. `now_ns` is on the frame clock, and `None` when no frame will
    /// come that could send it later: every change then goes at once.
    pub fn should_send(&self, change: AccessibilityChange, now_ns: Option<i64>) -> bool {
        match change {
            AccessibilityChange::None => false,
            AccessibilityChange::Urgent => true,
            AccessibilityChange::Routine => !self.active || self.due(now_ns),
        }
    }

    /// A clock that went back starts a new interval.
    fn due(&self, now_ns: Option<i64>) -> bool {
        match (now_ns, self.last_sent_ns) {
            (Some(now), Some(last)) => now < last || now - last >= self.interval_ns,
            _ => true,
        }
    }

    /// Starts a new interval at `now_ns`. Ignored while the adapter is inactive or there is no
    /// clock.
    pub fn sent(&mut self, now_ns: Option<i64>) {
        if self.active
            && let Some(now) = now_ns
        {
            self.last_sent_ns = Some(now);
        }
    }

    /// When the held change is due, on the frame clock. It may be in the past. `None` if nothing is
    /// held.
    pub fn deadline_ns(&self, change: AccessibilityChange) -> Option<i64> {
        let owed = self.active && change == AccessibilityChange::Routine;
        owed.then_some(self.last_sent_ns?)
            .map(|last| last.saturating_add(self.interval_ns))
    }

    /// Resets the state after the adapter was replaced, so that a service gets the whole tree
    /// again. Keeps the count and the interval.
    pub fn forget_tree(&mut self) {
        self.active = false;
        self.last_sent_ns = None;
    }
}

/// Event batches to raise, oldest first, at most [`MAX_PENDING`].
///
/// Raise them only after the borrow of the host has ended, since that can call back into the
/// platform's view.
pub struct PendingEvents<E> {
    events: VecDeque<E>,
}

impl<E> Default for PendingEvents<E> {
    fn default() -> PendingEvents<E> {
        PendingEvents {
            events: VecDeque::new(),
        }
    }
}

impl<E> PendingEvents<E> {
    /// Adds a batch, dropping the oldest if [`MAX_PENDING`] wait.
    pub fn push(&mut self, events: E) {
        if self.events.len() == MAX_PENDING {
            self.events.pop_front();
        }
        self.events.push_back(events);
    }

    /// Takes every batch, oldest first.
    pub fn take(&mut self) -> Vec<E> {
        self.events.drain(..).collect()
    }

    /// How many batches wait.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether no batch waits.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// Prints the count only: a batch can hold text from the screen.
impl<E> fmt::Debug for PendingEvents<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingEvents")
            .field("len", &self.events.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
