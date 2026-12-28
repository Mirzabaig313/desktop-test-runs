//! Bounded waits for the system's answers. The answer's end of a channel goes to the system's
//! completion, which owns it: it may come after the wait gave up, more than once, or never.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

/// Takes one answer of the system's, on any thread. Dropped uncalled, it ends the wait.
pub type Done<T> = Box<dyn FnOnce(T) + Send>;

/// The end of a wait, or of several in a row.
#[derive(Debug)]
pub struct Bound {
    end: Instant,
}

impl Bound {
    /// A bound that ends `wait` from now.
    pub fn of(wait: Duration) -> Bound {
        Bound {
            end: Instant::now() + wait,
        }
    }

    /// What is left of it; zero past its end.
    pub fn left(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }
}

/// An answer that was asked for.
#[derive(Debug)]
pub struct Answer<T>(Receiver<T>);

/// Runs `start`, which asks the system, and returns with the answer still to come.
pub fn ask<T: Send + 'static>(start: impl FnOnce(Done<T>)) -> Answer<T> {
    let (answer_to, answer) = sync_channel(1);
    start(Box::new(move |value| {
        // The wait may have given up.
        let _ = answer_to.try_send(value);
    }));
    Answer(answer)
}

impl<T> Answer<T> {
    /// The answer, within `bound`; `None` past it, and at once when no answer can come.
    pub fn wait(self, bound: &Bound) -> Option<T> {
        self.0.recv_timeout(bound.left()).ok()
    }
}
