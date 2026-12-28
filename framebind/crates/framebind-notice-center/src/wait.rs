//! Bounded waits for the system's answers. The system's completion owns the sending end of a
//! channel, so an answer may come after the wait gave up, or never.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

/// Takes one answer of the system's, on any thread. Dropping it uncalled ends the wait.
pub type Done<T> = Box<dyn FnOnce(T) + Send>;

/// A deadline for one wait or several in a row.
#[derive(Debug)]
pub struct Bound {
    end: Instant,
}

impl Bound {
    /// A deadline `wait` from now.
    pub fn of(wait: Duration) -> Bound {
        Bound {
            end: Instant::now() + wait,
        }
    }

    /// The time left. Zero after the deadline.
    pub fn left(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }
}

/// An answer that is still to come.
#[derive(Debug)]
pub struct Answer<T>(Receiver<T>);

/// Runs `start`, which asks the system, and returns the pending answer.
pub fn ask<T: Send + 'static>(start: impl FnOnce(Done<T>)) -> Answer<T> {
    let (answer_to, answer) = sync_channel(1);
    start(Box::new(move |value| {
        // The wait may have given up.
        let _ = answer_to.try_send(value);
    }));
    Answer(answer)
}

impl<T> Answer<T> {
    /// Waits for the answer. `None` after the deadline, or as soon as no answer can come.
    pub fn wait(self, bound: &Bound) -> Option<T> {
        self.0.recv_timeout(bound.left()).ok()
    }
}
