//! The engine's time, which a test can hold still.

use std::time::{Duration, Instant};

/// The time since the engine was made.
pub(super) struct Clock {
    started: Instant,
    /// The time of a clock that only a test moves ([`testing`](super::testing)).
    pub(super) held: Option<Duration>,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock {
            started: Instant::now(),
            held: None,
        }
    }
}

impl Clock {
    pub(super) fn now(&self) -> Duration {
        self.held.unwrap_or_else(|| self.started.elapsed())
    }
}
