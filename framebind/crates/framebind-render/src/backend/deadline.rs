//! A shared time limit for a backend's waits.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// When one backend's waits have to be over. The UI thread sets it while the render thread may
/// already be waiting. Neither side blocks. A backend that can cut its waits hands it out with
/// [`RenderBackend::deadline`](super::RenderBackend::deadline).
#[derive(Debug, Default)]
pub struct BackendDeadline {
    end_by: OnceLock<Instant>,
}

impl BackendDeadline {
    /// Ends the backend's waits at `at`. Only the first call counts.
    pub fn end_by(&self, at: Instant) {
        let _ = self.end_by.set(at);
    }

    /// How long a wait that starts now may last: `at_most`, cut at the time set by
    /// [`Self::end_by`].
    pub fn time_left(&self, at_most: Duration) -> Duration {
        self.end_by.get().map_or(at_most, |at| {
            at.saturating_duration_since(Instant::now()).min(at_most)
        })
    }
}
