//! The pacing of a host's accessibility updates, shared by every platform: how often routine
//! changes of the app's tree reach the platform's screen reader ([`Pacing`]), and how many event
//! batches wait to be raised ([`PendingEvents`]).
//!
//! A platform's wrapper owns the adapter and the clock; this module holds the policy. Both types
//! are UI-thread values with no locks.

use std::collections::VecDeque;
use std::fmt;

use framebind_core::AccessibilityChange;

/// `ViewConfiguration.getSendRecurringAccessibilityEventsInterval()`'s value on every Android
/// release so far: views send `TYPE_WINDOW_CONTENT_CHANGED` at most once per this while their
/// content keeps changing. The method is a hidden API (`max-target-o`): apps targeting Android 9
/// or later are refused it, with an error in the log, so the host uses this constant instead of
/// asking.
pub const DEFAULT_INTERVAL_MS: i64 = 100;
/// The longest interval taken from the platform: a screen reader a second behind the screen is
/// already too far behind.
pub const MAX_INTERVAL_MS: i64 = 1_000;

/// Event batches kept for `nativeA11yFlush` at most. Kotlin flushes after every call into the
/// host, so a handful wait at a time; past this, the oldest go. A lost event costs TalkBack an
/// announcement, never the tree, which it reads from the adapter.
pub const MAX_PENDING: usize = 64;

/// When changes of the app's tree go to the platform's adapter.
///
/// A [routine](AccessibilityChange::Routine) change (a scroll, an animation, a list filling in)
/// goes out at once when the last update is an interval old, and otherwise waits until it is
/// ([`Pacing::deadline_ns`]): while things move, the tree is built, diffed and announced once per
/// interval, not on every frame, and the update at the deadline leaves the screen reader on the
/// final state. An [urgent](AccessibilityChange::Urgent) change never waits. While no service
/// has asked for a tree, nothing waits either.
#[derive(Debug)]
pub struct Pacing {
    /// Routine changes go out at most once per this (ns).
    interval_ns: i64,
    /// When the adapter was last handed a change, on the frame clock (ns); `None` before the
    /// first.
    last_sent_ns: Option<i64>,
    /// Trees built, all told (wrapping). Building costs a pass over the painted elements, so it
    /// happens only while a service is on and the tree changed.
    built: u32,
    /// The adapter asked for a tree, so it is active: it takes every change from then on.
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
    /// Sets the interval routine changes wait for ([`DEFAULT_INTERVAL_MS`] until set). One
    /// outside 0..=[`MAX_INTERVAL_MS`] is taken as [`DEFAULT_INTERVAL_MS`]; 0 sends every change
    /// at once.
    pub fn set_interval_ms(&mut self, ms: i64) {
        let ms = if (0..=MAX_INTERVAL_MS).contains(&ms) {
            ms
        } else {
            DEFAULT_INTERVAL_MS
        };
        self.interval_ns = ms * 1_000_000;
    }

    /// The interval routine changes wait for, in ns.
    pub fn interval_ns(&self) -> i64 {
        self.interval_ns
    }

    /// Notes that a tree was built for the adapter: it counts, and the adapter is active from
    /// then on.
    pub fn tree_built(&mut self) {
        self.built = self.built.wrapping_add(1);
        self.active = true;
    }

    /// Trees built so far (wrapping).
    pub fn trees_built(&self) -> u32 {
        self.built
    }

    /// Whether the adapter asked for a tree and takes every change.
    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Whether a change of this kind goes to the adapter at `now_ns`, on the frame clock, or
    /// `None` when no frame will come to send a change that waits (no surface draws): then every
    /// change goes at once. An inactive adapter holds nothing back either.
    pub fn should_send(&self, change: AccessibilityChange, now_ns: Option<i64>) -> bool {
        match change {
            AccessibilityChange::None => false,
            AccessibilityChange::Urgent => true,
            AccessibilityChange::Routine => !self.active || self.due(now_ns),
        }
    }

    /// Whether a routine change may go out at `now_ns`: an interval has passed since the last
    /// update, or there is no clock to wait by. A clock that went back (a new base) starts
    /// afresh.
    fn due(&self, now_ns: Option<i64>) -> bool {
        match (now_ns, self.last_sent_ns) {
            (Some(now), Some(last)) => now < last || now - last >= self.interval_ns,
            _ => true,
        }
    }

    /// Notes that the adapter was just handed a change at `now_ns`, so the next interval starts
    /// from it. Nothing is noted while the adapter is inactive or without a clock.
    pub fn sent(&mut self, now_ns: Option<i64>) {
        if self.active
            && let Some(now) = now_ns
        {
            self.last_sent_ns = Some(now);
        }
    }

    /// When a routine change held back is due, on the frame clock, or `None` when none is: the
    /// adapter is inactive, nothing was sent yet, or `change` is not routine. A time already
    /// past means "now".
    pub fn deadline_ns(&self, change: AccessibilityChange) -> Option<i64> {
        let owed = self.active && change == AccessibilityChange::Routine;
        owed.then_some(self.last_sent_ns?)
            .map(|last| last.saturating_add(self.interval_ns))
    }

    /// The adapter was dropped for a fresh one (a wipe): it is inactive and the last send is
    /// forgotten, so it gets the whole tree when a service asks again. The count and the
    /// interval stay.
    pub fn forget_tree(&mut self) {
        self.active = false;
        self.last_sent_ns = None;
    }
}

/// Event batches waiting to be raised, oldest first, at most [`MAX_PENDING`]: past that the
/// oldest is dropped.
///
/// A platform raises them once its borrow of the host has ended, as raising one can call back
/// into the platform's view.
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
    /// Adds a batch, dropping the oldest first when [`MAX_PENDING`] wait.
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

/// Prints the count only: a batch can hold what the screen reader is told.
impl<E> fmt::Debug for PendingEvents<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingEvents")
            .field("len", &self.events.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
