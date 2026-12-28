//! The engine's time, which a test can hold still.

use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

pub(super) struct Clock {
    started: Instant,
    /// The time of a clock that only a test moves ([`testing`](super::testing)).
    pub(super) held: Option<Duration>,
    /// With a held clock, the threads that wait, each with the time at which it last looked.
    waiting: Vec<(ThreadId, Duration)>,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock {
            started: Instant::now(),
            held: None,
            waiting: Vec::new(),
        }
    }
}

impl Clock {
    pub(super) fn now(&self) -> Duration {
        self.held.unwrap_or_else(|| self.started.elapsed())
    }

    /// This thread waits from here on, for a time or a change. Noted with a held clock only.
    pub(super) fn begin_wait(&mut self) {
        if let Some(now) = self.held {
            self.waiting.push((thread::current().id(), now));
        }
    }

    pub(super) fn end_wait(&mut self) {
        let own = thread::current().id();
        self.waiting.retain(|(waiting, _)| *waiting != own);
    }

    /// Whether `thread` waits and has seen the time that it is.
    pub(super) fn has_waiting(&self, thread: ThreadId) -> bool {
        let now = self.now();
        let is_it =
            |(waiting, looked_at): &(ThreadId, Duration)| *waiting == thread && *looked_at == now;
        self.waiting.iter().any(is_it)
    }

    /// How many threads wait and have seen the time that it is.
    pub(super) fn count_waiting(&self) -> usize {
        let now = self.now();
        let waiting = self.waiting.iter();
        waiting.filter(|(_, looked_at)| *looked_at == now).count()
    }
}
