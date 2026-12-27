//! Which scheduled toasts may still reach the notification center after they left the schedule.
//!
//! Windows' scheduler brings one that is due by itself, not in line with the program's calls. In
//! between it is in neither list, and it takes the place of a show that was made meanwhile: an old
//! text on top of a newer one. So a show waits until it is there.
//!
//! Plain values and times. `framebind-notice-center` keeps the same rule for Apple's systems.

use std::time::{Duration, Instant};

use framebind_plugin_notifications::{MAX_NOTIFICATIONS, NotificationId};

/// How long Windows may take to bring one that is due, in milliseconds. On Windows Server 2022 and
/// 2025 and on a Windows 11 it was there 510 to 581 ms after its time, and up to 13 ms of those in
/// neither list.
const ARRIVAL_MS: u32 = 1_000;

/// How much sooner than its time one may come, in milliseconds: one that is removed that shortly
/// before may come all the same.
const EARLY_MS: u32 = 100;

/// A toast that the schedule had when it was looked at, and that was asked to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) id: NotificationId,
    pub(crate) due: Instant,
    /// Windows did not let it go.
    pub(crate) is_refused: bool,
}

#[derive(Default)]
pub(super) struct Arrivals {
    ids: [Arrival; MAX_NOTIFICATIONS as usize],
}

#[derive(Clone, Copy, Default)]
struct Arrival {
    /// When the one that this run scheduled is due.
    due: Option<Instant>,
    /// One that left the schedule is there by then.
    there_by: Option<Instant>,
}

impl Arrival {
    /// One that is due at `due` came, or may come, by itself around `looked_at`.
    fn expect(&mut self, due: Instant, looked_at: Instant) {
        let latest = looked_at + Duration::from_millis(EARLY_MS.into());
        let there_by = due.min(latest) + Duration::from_millis(ARRIVAL_MS.into());
        self.there_by = self.there_by.max(Some(there_by));
    }
}

impl Arrivals {
    fn id(&mut self, id: NotificationId) -> &mut Arrival {
        // A `NotificationId` is under `MAX_NOTIFICATIONS`.
        &mut self.ids[id.number() as usize]
    }

    /// Windows took a toast of `id` for this time.
    pub(super) fn is_scheduled(&mut self, id: NotificationId, due: Instant) {
        self.id(id).due = Some(due);
    }

    /// A removal of `ids` found these in the schedule, and was over at `looked_at`. One of this run's
    /// that it did not find any more has come due.
    pub(super) fn note(&mut self, ids: &[NotificationId], found: &[Waiting], looked_at: Instant) {
        let soon = looked_at + Duration::from_millis(EARLY_MS.into());
        for id in ids {
            let arrival = self.id(*id);
            let mut own_left = arrival.due.take();
            for waiting in found.iter().filter(|waiting| waiting.id == *id) {
                own_left = None;
                if waiting.is_refused || waiting.due <= soon {
                    arrival.expect(waiting.due, looked_at);
                }
            }
            if let Some(due) = own_left {
                arrival.expect(due, looked_at);
            }
        }
    }

    /// How long until nothing older of `id` can come any more.
    pub(super) fn left(&self, id: NotificationId, now: Instant) -> Duration {
        let there_by = self.ids[id.number() as usize].there_by;
        there_by.map_or(Duration::ZERO, |by| by.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests;
