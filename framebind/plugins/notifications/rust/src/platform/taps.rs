//! The way of a tap from the system to the app.
//!
//! One lock guards it, and no event is sent under it. A tap that comes while another one is being
//! sent leaves its numbers there, and the thread that sends takes them next. So the newest tap is
//! the last to go out, and a flood of taps does not queue.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::HalfEvents;

use super::reply::tap_event;
use crate::{NotificationId, Place, Tap, wire};

/// Where a surface tells of a tap, from any thread. It keeps one tap, the newest, until the app
/// listens.
#[derive(Clone)]
pub struct TapSink {
    taps: Arc<Mutex<Taps>>,
}

#[derive(Default)]
struct Taps {
    /// For the app, or for the tap being sent.
    waiting: Option<Tap>,
    /// `Some` while the app listens.
    events: Option<HalfEvents>,
    /// A thread sends an event, with the lock free, and looks here again after it.
    is_sending: bool,
    is_closed: bool,
}

impl TapSink {
    pub(super) fn new() -> TapSink {
        TapSink {
            taps: Arc::default(),
        }
    }

    /// The user tapped the notification `id`, which leads to `place`. Another program can have made
    /// the numbers up, so pass them as the system gave them: a tap with an `id` that is none, or a
    /// `place` that is no `u32`, is ignored, and so is every tap after the close. If the numbers
    /// cannot be read, do not call this. It does not wait.
    pub fn tell(&self, id: i64, place: i64) {
        let id = u32::try_from(id).ok().and_then(NotificationId::try_new);
        let place = u32::try_from(place).ok().map(Place::new);
        let (Some(id), Some(place)) = (id, place) else {
            return;
        };
        let mut taps = self.lock();
        if taps.is_closed {
            return;
        }
        taps.waiting = Some(Tap::new(id, place));
        drop(taps);
        self.send_waiting();
    }

    /// Returns false once closed.
    pub(super) fn listen(&self, events: HalfEvents) -> bool {
        let mut taps = self.lock();
        if taps.is_closed {
            return false;
        }
        let ended = taps.events.replace(events);
        drop(taps);
        drop(ended);
        self.send_waiting();
        true
    }

    /// A tap waits for the next listener again.
    pub(super) fn unlisten(&self) {
        let ended = self.lock().events.take();
        drop(ended);
    }

    /// No tap is told or kept from now on.
    pub(super) fn close(&self) {
        let mut taps = self.lock();
        taps.is_closed = true;
        taps.waiting = None;
        let ended = taps.events.take();
        drop(taps);
        drop(ended);
    }

    fn send_waiting(&self) {
        while let Some((tap, events)) = self.next_to_send() {
            let _sending = Sending(self);
            events.emit(wire::TAPPED, tap_event(tap));
        }
    }

    fn next_to_send(&self) -> Option<(Tap, HalfEvents)> {
        let mut taps = self.lock();
        if taps.is_sending {
            return None;
        }
        let events = taps.events.clone()?;
        let tap = taps.waiting.take()?;
        taps.is_sending = true;
        Some((tap, events))
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, Taps> {
        self.taps.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An event being sent. It is over when this drops, by a panic in the host's end too.
struct Sending<'a>(&'a TapSink);

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.lock().is_sending = false;
    }
}

impl fmt::Debug for TapSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let taps = self.lock();
        f.debug_struct("TapSink")
            .field("has_waiting", &taps.waiting.is_some())
            .field("is_listening", &taps.events.is_some())
            .finish_non_exhaustive()
    }
}
