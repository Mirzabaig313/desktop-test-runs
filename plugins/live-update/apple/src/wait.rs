//! Bounded waits for the system's answers. The answer's end of a channel goes to the system's
//! completion, which owns it: it may come after the wait gave up, more than once, or never.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};

/// Takes one answer of the system's, on any thread. Dropped uncalled, it ends the wait.
pub(crate) type Done<T> = Box<dyn FnOnce(T) + Send>;

/// The end of a wait, or of several in a row.
pub(crate) struct Bound {
    end: Instant,
}

impl Bound {
    pub(crate) fn of(wait: Duration) -> Bound {
        Bound {
            end: Instant::now() + wait,
        }
    }

    pub(crate) fn left(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }
}

/// An answer that was asked for.
pub(crate) struct Answer<T>(Receiver<T>);

/// Runs `start`, which asks the system, and returns with the answer still to come.
pub(crate) fn ask<T: Send + 'static>(start: impl FnOnce(Done<T>)) -> Answer<T> {
    let (answer_to, answer) = sync_channel(1);
    start(Box::new(move |value| {
        // The wait may have given up.
        let _ = answer_to.try_send(value);
    }));
    Answer(answer)
}

impl<T> Answer<T> {
    /// The answer, within `bound`; `None` past it, and at once when no answer can come.
    pub(crate) fn wait(self, bound: &Bound) -> Option<T> {
        self.0.recv_timeout(bound.left()).ok()
    }
}

/// The failure of a call. `message` is fixed text.
pub(crate) fn failed(message: &'static str) -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    }
}
