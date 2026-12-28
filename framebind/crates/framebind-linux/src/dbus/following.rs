//! How the host stays on a bus for as long as the app runs: a connection that is lost, or that never
//! came, is made again after a pause, until the stop fires.
//!
//! **Large futures are boxed.** An `async fn` that takes a future keeps it twice, as its argument and
//! where it awaits it, so each of a few such functions around a call of `zbus`'s doubles its size, and
//! the whole overflows the thread's stack. What takes a future here boxes it before that.

use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use framebind_portal::{Bus, Connection, connect, drive, end_connection, within};
use futures_lite::stream::Stream;
use futures_lite::{FutureExt, StreamExt, future};

use super::locks::LockSource;
use super::{Client, Stop};

/// The longest the connection takes before the start gives up, in milliseconds.
const START_BOUND_MS: u32 = 3_000;
/// The longest the connection's end takes, in milliseconds. It waits for no other process, and is
/// within the close's wait for the thread (`CLOSE_WAIT`), as `framebind-portal`'s own bound, all of
/// that wait, is not.
const END_BOUND_MS: u32 = 250;
/// The first pause before a lost bus is looked for, in milliseconds. Each later one is twice as long.
const FIRST_RETURN_PAUSE_MS: u32 = 1_000;
/// The longest such pause, in milliseconds: one look a minute costs nothing that can be measured, and
/// the app is without a word on the lock no longer than that once the bus is back.
const MAX_RETURN_PAUSE_MS: u32 = 60_000;
/// How long `systemd-logind` may be lost before the app is masked, in milliseconds: the tries after 1
/// and 3 seconds come before it, so a bus that is back soon makes the mask flicker for nobody.
const LOST_BUS_GRACE_MS: u32 = 5_000;

/// The pauses between two tries.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pauses {
    first_ms: u32,
    max_ms: u32,
    next_ms: u32,
    /// [`LOST_BUS_GRACE_MS`], or a test's own.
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

    /// The pause after a try that lasted `lasted`, in milliseconds. One that lasted as long as the
    /// longest pause begins the count again; a program that ends each new connection at once does
    /// not.
    pub(super) fn after(&mut self, lasted: Duration) -> u32 {
        if lasted >= Duration::from_millis(self.max_ms.into()) {
            self.next_ms = self.first_ms;
        }
        let pause_ms = self.next_ms;
        self.next_ms = pause_ms.saturating_mul(2).min(self.max_ms);
        pause_ms
    }
}

/// Why nothing is followed any more on a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// The connection ended, or did not answer in time.
    Lost,
    /// The bus answered that what is asked for is not there. It is looked for again after the longest
    /// pause: nobody tells the host when it comes.
    Absent,
}

/// Runs `follow` on a connection to `bus`, and on a new one each time it is lost, until the stop
/// fires. Each connection has ended before the next.
///
/// `follow` is told whether an earlier try was made: something may have been told in between.
/// `lost` is called after each try that found no connection (`true`) or lost it.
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
                // What used the connection is dropped with this statement, stopped or not.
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

/// What the app is told while `systemd-logind` is lost.
///
/// The session can be locked in that time and nobody would say so, and the lock is what keeps an
/// app's secrets from whoever is at the screen. So a `logind` that was followed and is lost for
/// longer than the grace counts as a lock, until its hint was read again. It costs little when the
/// session is not locked: the app is masked once, and the first key, click or touch in its window
/// ends that, as it ends a lock that nobody takes back.
///
/// - **Never there** (a container, a sandbox, another init): nothing is told. It is no loss, and such
///   an app must not be masked for good.
/// - **Lost while the session is locked:** `logind`'s own word stays. Neither the loss nor its end
///   takes it back.
/// - **Lost for a moment:** nothing is told.
///
/// Told once for each loss, so a user who goes on in the window is not masked again by the tries.
/// The session bus has no such rule: it ends with the session and its programs.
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

    /// `logind`'s signals come from here on. What happened before is not known.
    pub(super) fn follows(&self) {
        self.is_followed.set(true);
    }

    /// `logind` said whether the session is locked, after its word was taken.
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

    /// Tells of the lock when a grace is over. It never ends, and is polled after what calls the rest.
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

/// Waits for `pause_ms` milliseconds, with no wakeup in between.
pub(super) async fn pause(pause_ms: u32) {
    within(pause_ms, future::pending::<()>()).await;
}

/// `step`'s value, or `None` once the host's stop fired, at which `step` is dropped.
async fn unless_stopped<T>(stop: &Stop, step: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        stop.fired().await;
        None
    };
    stopped.or(async { Some(step.await) }).await
}

/// `step`'s value, with what comes on `signals` meanwhile given to `take`.
///
/// `zbus` reads nothing more from the socket while one stream is full (64 messages), the answer that
/// `step` waits for included, and any program can send signals that `zbus` finds out as foreign only
/// when the stream is read. So a stream is read from the moment it is there.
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

/// The lines of a bus that is lost, each once for a thread, however often a program ends the
/// connection.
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
