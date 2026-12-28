//! Keeps the host on a bus: connects, follows, and connects again after a pause until the stop
//! fires.
//!
//! Futures passed around here are boxed. An `async fn` stores a future it takes twice, as its
//! argument and where it awaits it, so a few nested calls around `zbus` would overflow the thread's
//! stack.

use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use framebind_portal::{Bus, Connection, connect, drive, end_connection, within};
use futures_lite::stream::Stream;
use futures_lite::{FutureExt, StreamExt, future};

use super::locks::LockSource;
use super::{Client, Stop};

/// The longest a connection attempt takes.
const START_BOUND_MS: u32 = 3_000;
/// The longest the end of a connection takes. Must stay below `CLOSE_WAIT`.
const END_BOUND_MS: u32 = 250;
/// The first pause before reconnecting. It doubles each time.
const FIRST_RETURN_PAUSE_MS: u32 = 1_000;
/// The longest such pause.
const MAX_RETURN_PAUSE_MS: u32 = 60_000;
/// How long `systemd-logind` may be gone before the app is masked. Reconnects are tried 1 and 3
/// seconds after the loss, so a short loss does not mask it.
const LOST_BUS_GRACE_MS: u32 = 5_000;

/// The pauses between two tries.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pauses {
    first_ms: u32,
    max_ms: u32,
    next_ms: u32,
    /// See [`LOST_BUS_GRACE_MS`].
    grace_ms: u32,
}

impl Pauses {
    pub(super) const OF_THE_HOST: Pauses = Pauses::new(
        FIRST_RETURN_PAUSE_MS,
        MAX_RETURN_PAUSE_MS,
        LOST_BUS_GRACE_MS,
    );

    pub(super) const fn new(first_ms: u32, max_ms: u32, grace_ms: u32) -> Pauses {
        Pauses {
            first_ms,
            max_ms,
            next_ms: first_ms,
            grace_ms,
        }
    }

    /// The pause after a try that lasted `lasted`. Only a connection that lasted as long as the
    /// longest pause resets the pauses, so a peer that drops each new connection does not.
    pub(super) fn after(&mut self, lasted: Duration) -> u32 {
        if lasted >= Duration::from_millis(self.max_ms.into()) {
            self.next_ms = self.first_ms;
        }
        let pause_ms = self.next_ms;
        self.next_ms = pause_ms.saturating_mul(2).min(self.max_ms);
        pause_ms
    }
}

/// Why following ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// The connection ended or did not answer in time.
    Lost,
    /// The bus says that the service is not there. It is tried again after the longest pause.
    Absent,
}

/// Runs `follow` on a connection to `bus`, and again on a new one each time it is lost.
///
/// `follow` gets `true` after the first try, when signals may have been missed. `lost` is called
/// with `true` if no connection could be made, and with `false` if one was lost.
pub(super) async fn stay_on_bus(
    bus: &Bus,
    stop: &Stop,
    mut pauses: Pauses,
    lost: impl Fn(bool),
    follow: impl AsyncFn(&Connection, bool) -> Ended,
) {
    let mut is_return = false;
    loop {
        let begun = Instant::now();
        let start = within(START_BOUND_MS, Box::pin(connect(bus)));
        let Some(connection) = unless_stopped(stop, start).await else {
            return;
        };
        let ended = match connection.flatten() {
            None => {
                lost(true);
                Ended::Lost
            }
            Some(connection) => {
                // `work` is dropped here, before the connection ends.
                let work = Box::pin(follow(&connection, is_return)).or(drive(&connection));
                let ended = unless_stopped(stop, work).await;
                within(END_BOUND_MS, end_connection(connection)).await;
                let Some(ended) = ended else {
                    return;
                };
                if ended == Ended::Lost {
                    lost(false);
                }
                ended
            }
        };
        let pause = pause(match ended {
            Ended::Lost => pauses.after(begun.elapsed()),
            Ended::Absent => pauses.max_ms,
        });
        if unless_stopped(stop, pause).await.is_none() {
            return;
        }
        is_return = true;
    }
}

/// Masks the app while `systemd-logind` is lost.
///
/// The session could be locked in that time without the host knowing. A `logind` that was followed
/// and stays away longer than the grace period therefore counts as a lock, until its state is known
/// again. The user's next input in the window ends it like any lock.
///
/// A `logind` that was never there (a container, another init) masks nothing. Each loss counts
/// once, so later tries do not mask the app again. The session bus needs no such rule, because it
/// ends with the session.
pub(super) struct Gap<'a> {
    client: &'a Client,
    grace_ms: u32,
    is_followed: Cell<bool>,
    grace: RefCell<Option<Pin<Box<dyn Future<Output = ()>>>>>,
}

impl Gap<'_> {
    pub(super) fn new(client: &Client, pauses: Pauses) -> Gap<'_> {
        Gap {
            client,
            grace_ms: pauses.grace_ms,
            is_followed: Cell::new(false),
            grace: RefCell::new(None),
        }
    }

    /// `logind`'s signals arrive from here on.
    pub(super) fn follows(&self) {
        self.is_followed.set(true);
    }

    /// The lock state is known again.
    pub(super) fn knows(&self) {
        self.grace.take();
        self.client.session_locked(LockSource::LostBus, false);
    }

    pub(super) fn lost(&self) {
        if self.is_followed.take() && self.grace.borrow().is_none() {
            let grace = Box::pin(pause(self.grace_ms));
            self.grace.replace(Some(grace));
        }
    }

    /// Reports the lock when the grace period ends. Never returns.
    pub(super) async fn watch<T>(&self) -> T {
        future::poll_fn(|cx| {
            let mut grace = self.grace.borrow_mut();
            if let Some(running) = &mut *grace
                && running.as_mut().poll(cx).is_ready()
            {
                *grace = None;
                self.client.session_locked(LockSource::LostBus, true);
            }
            Poll::Pending
        })
        .await
    }
}

pub(super) async fn pause(pause_ms: u32) {
    within(pause_ms, future::pending::<()>()).await;
}

/// Runs `step`, or drops it and returns `None` once the stop fires.
async fn unless_stopped<T>(stop: &Stop, step: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        stop.fired().await;
        None
    };
    stopped.or(async { Some(step.await) }).await
}

/// Runs `step` and passes the signals that arrive meanwhile to `take`.
///
/// `zbus` stops reading the socket while a stream is full, and any program can fill one: foreign
/// senders are filtered out only when the stream is read.
pub(super) fn beside<S, T>(
    signals: &mut (impl Stream<Item = S> + Unpin),
    take: impl Fn(S),
    step: impl Future<Output = T>,
) -> impl Future<Output = T> {
    let read = async move {
        while let Some(signal) = signals.next().await {
            take(signal);
        }
        // The connection ended, which ends `step` too.
        future::pending::<T>().await
    };
    Box::pin(step).or(read)
}

impl Client {
    pub(super) fn log_once(&self, line: &'static str) {
        let mut logged = super::lock(&self.lost_lines);
        if !logged.contains(&line) {
            logged.push(line);
            drop(logged);
            (self.errors)(line);
        }
    }
}
