//! When a backend has to have ended, told to it by the UI thread past the render thread's inbox.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// When one backend's waits have to be over, shared with the UI thread, which can so cut a wait that
/// has begun or is about to. A backend that can cut its waits hands it out with
/// [`RenderBackend::deadline`](super::RenderBackend::deadline). Reading and writing never blocks.
#[derive(Debug, Default)]
pub struct BackendDeadline {
    end_by: OnceLock<Instant>,
}

impl BackendDeadline {
    /// The backend is to have ended at `at`: its waits end by then. The first call counts.
    pub fn end_by(&self, at: Instant) {
        let _ = self.end_by.set(at);
    }

    /// How long a wait that starts now may last: `at_most`, and no longer than until
    /// [`Self::end_by`]'s time, past which it is zero.
    pub fn time_left(&self, at_most: Duration) -> Duration {
        self.end_by.get().map_or(at_most, |at| {
            at.saturating_duration_since(Instant::now()).min(at_most)
        })
    }
}
