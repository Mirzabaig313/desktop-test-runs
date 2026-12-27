//! When a tap is told: at once, or a quarter of a second after the one before. Plain values; the
//! threads and the lock are the parent's.

use std::time::Duration;

use framebind_plugin_notifications::{NotificationId, Place};

/// How soon after a tap the next one is told, in milliseconds. Of those that come sooner the newest
/// is told when the time is over, so that a flood of calls reaches the app, and raises its window,
/// four times a second at most. The Linux half has the same.
pub(super) const MIN_TAP_INTERVAL_MS: u32 = 250;

pub(super) type Tapped = (NotificationId, Place);

#[derive(Default)]
pub(super) struct Turns {
    /// The newest tap that is not told.
    tap: Option<Tapped>,
    /// Somebody tapped since the last turn, with or without two good numbers.
    is_asked: bool,
    last_at: Option<Duration>,
}

impl Turns {
    /// A tap came. One with no good numbers asks for the window alone, and takes no other's place.
    pub(super) fn ask(&mut self, tap: Option<Tapped>) {
        self.tap = tap.or(self.tap);
        self.is_asked = true;
    }

    /// How long until the next turn; `None` when nobody asked.
    pub(super) fn left(&self, now: Duration) -> Option<Duration> {
        let interval = Duration::from_millis(MIN_TAP_INTERVAL_MS.into());
        let next_at = self.last_at.map_or(Duration::ZERO, |last| last + interval);
        self.is_asked.then(|| next_at.saturating_sub(now))
    }

    /// Begins a turn at `now`, with the tap to tell.
    pub(super) fn begin(&mut self, now: Duration) -> Option<Tapped> {
        self.is_asked = false;
        self.last_at = Some(now);
        self.tap.take()
    }
}

#[cfg(test)]
mod tests;
