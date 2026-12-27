//! The app's place on the session bus, where a tap on a notification arrives: which listen is
//! current, whether the desktop can tell the app of a tap, and the one thread that serves it,
//! `framebind-notice-taps`.
//!
//! **The way of a tap.** A notification has the action [`ACTION`] with its id and its place. The
//! desktop calls it with `ActivateAction` of `org.freedesktop.Application`, on the app's id as a
//! bus name and as a path. The bus starts the app first when nobody has that name and a service
//! file names it, and holds the call back until the app takes the name. [`call`] reads the call,
//! [`line`] gives its two numbers to the engine's [`TapSink`], and the token that came with it goes
//! to `framebind-portal`, for the host's window.
//!
//! **Any program of the user can make such a call.** What it reaches is in [`call`]: two numbers in
//! range, or nothing.
//!
//! **Who has the name.** The first copy of the app that takes it, until its thread ends. A second one
//! waits in the bus's queue for it and says until then that it is told of no tap.
//!
//! **Who has the thread** and its connection: an app that listens, and one that the bus started for a
//! tap. `dbus-daemon` kills a program that it started and that does not take its name in time, two
//! minutes as a rule, and an app can start locked and listen after the unlock. So such a half takes
//! the name as soon as the host set the app's id, and holds it until the close. The engine's sink
//! keeps the newest tap for the app's first listen. The half knows it by [`STARTER`], which
//! `dbus-daemon` gives such a program. `dbus-broker` gives it nothing and has no time limit: there
//! the call waits at the bus until the app listens.
//!
//! Both sleep while no call comes. They end when the app stops listening, unless the bus started it,
//! at the close, when this drops, and at once where the bus cannot start the app or refuses the name:
//! then no notification has the action, so no tap comes. `start` and `stop` run on the thread that
//! every half shares, so they change the state under its lock, wake the thread and wait for nothing.
//! The thread decides to end under that same lock, and a listen that finds it there is served by it,
//! so there is never a second one.
//!
//! No call of the bus's, of the sink's or of a waker's runs under the lock.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::thread;
use std::time::Duration;

use framebind_plugin_notifications::platform::TapSink;
use framebind_plugin_notifications::{NotificationId, Place};
use framebind_portal::notification::TapAction;
use framebind_portal::{Bus, end_connection, wait_for_app_id, within};
use framebind_text::unwind::drop_panic_payload;
use futures_lite::FutureExt;
use futures_lite::future::{pending, poll_fn};

mod call;
mod line;
#[cfg(test)]
pub(crate) mod tests;

use line::Relay;

/// The one action the app has, by the name that comes with a call.
const ACTION: &str = "framebind-notice";

/// The thread that takes the calls.
const TAPS_THREAD: &str = "framebind-notice-taps";

/// The variable that `dbus-daemon` sets for a program that it starts, with the kind of the bus. What
/// that program starts inherits it: an app of which that is so holds its name too, at the cost of
/// one sleeping thread and one connection.
const STARTER: &str = "DBUS_STARTER_BUS_TYPE";

/// The longest a half that the bus started waits for the app's id, in milliseconds: the host sets it
/// right after the app made its halves. Past it the app has none, and so no name.
const MAX_APP_ID_WAIT_MS: u32 = 10_000;

/// The longest the thread waits for the bus to take its connection, and then for its answers about
/// the app's name, in milliseconds for each of the two. Past it the bus counts as lost.
const MAX_BUS_CALL_MS: u32 = 2_000;

/// The longest a post waits to learn whether the app is told of taps, in milliseconds: with the
/// post's own 2 seconds, less than the engine waits. Past it the post has no action. The look
/// whether the bus can start an app that does not listen has the same time.
const MAX_STANDING_WAIT_MS: u32 = 1_000;

/// The first wait before the thread looks for a bus that it lost, in milliseconds. Each later one is
/// twice as long.
const FIRST_RETURN_WAIT_MS: u32 = 1_000;

/// How often the thread looks for a lost bus in a row, with no connection between that had the app's
/// name. After that it ends, and the next post starts it again. One that had the name begins the
/// count again: any program can end the connection with one message that `zbus` does not read.
const MAX_RETURNS: u32 = 6;

/// The app's taps. Dropped, it ends the thread.
pub(crate) struct Taps {
    shared: Arc<Shared>,
}

/// What the half's calls and the thread share.
struct Shared {
    bus: Bus,
    /// A test's own app id, in the place of the process's.
    test_id: Option<&'static str>,
    sink: TapSink,
    /// [`FIRST_RETURN_WAIT_MS`], or a test's own.
    first_wait_ms: u32,
    /// The bus started the app, so the name is held also while the app does not listen.
    is_bus_started: bool,
    /// Runs on the thread once its connection ended, before it decides whether it ends too.
    #[cfg(test)]
    at_leave: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    state: Mutex<State>,
    /// Told when `standing` is known, and when the app stops listening.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    is_listening: bool,
    /// How often the app began to listen.
    listens: u64,
    is_closed: bool,
    /// A connection had the app's name since the thread last looked.
    had_name: bool,
    /// The thread runs and has not decided to end.
    has_thread: bool,
    standing: Standing,
    /// Whether a service file names the app, as the bus last answered.
    can_start: Option<bool>,
    /// Wakes the thread where it waits.
    waker: Option<Waker>,
}

/// What the app is told of a tap, while it listens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Standing {
    /// The thread is asking.
    #[default]
    Unknown,
    /// The app has its name, and the bus starts it for a call.
    Told,
    /// The bus cannot start the app, another program has its name, or the bus is lost for now.
    NotTold,
    /// The thread ended, as the bus did or since the system started none. The next post starts it
    /// again.
    Gone,
}

/// How the thread's work over one connection ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The app stopped listening.
    Stopped,
    /// The bus cannot start the app, or does not give it its name.
    Refused,
    /// The bus went, was never there, or did not answer.
    Lost,
}

impl Taps {
    /// The taps of the app on the session bus, for `sink`. In a program that the bus started it takes
    /// the app's name at once, on its thread; in any other it connects to nothing.
    pub(crate) fn new(sink: TapSink) -> Taps {
        let is_bus_started = std::env::var(STARTER).is_ok_and(|bus| bus == "session");
        Taps::on(
            Bus::Session,
            None,
            FIRST_RETURN_WAIT_MS,
            is_bus_started,
            sink,
        )
    }

    pub(crate) fn on(
        bus: Bus,
        test_id: Option<&'static str>,
        first_wait_ms: u32,
        is_bus_started: bool,
        sink: TapSink,
    ) -> Taps {
        let shared = Arc::new(Shared {
            bus,
            test_id,
            sink,
            first_wait_ms,
            is_bus_started,
            #[cfg(test)]
            at_leave: Mutex::default(),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        shared.ensure_thread();
        Taps { shared }
    }

    /// The app listens. Waits for nothing.
    pub(crate) fn start(&self) {
        self.shared.start();
    }

    /// The app does not listen any more: the thread and its connection end, unless the bus started
    /// the app. Waits for nothing.
    pub(crate) fn stop(&self) {
        self.shared.change(|state| state.is_listening = false);
    }

    /// The half closes: the thread and its connection end for good. Waits for nothing.
    pub(crate) fn close(&self) {
        self.shared.change(|state| {
            state.is_listening = false;
            state.is_closed = true;
        });
    }

    /// Whether the app can be told which notification was tapped: while it listens, whether it is
    /// now, else whether the bus can start it. The bus is asked once, and again at each listen.
    pub(crate) fn can_tell(&self) -> bool {
        self.shared.can_tell()
    }

    /// The action of the notification `id` that leads to `place`; `None` where a tap would not reach
    /// the app. With an action a tap does nothing at all where the bus cannot start the app, and
    /// starts a second copy of one that runs and does not have its name.
    pub(crate) fn action(&self, id: NotificationId, place: Place) -> Option<TapAction> {
        let target = (id.number(), place.number());
        self.shared
            .is_told()
            .then(|| TapAction::new(ACTION, target))
    }

    /// Whether the bus was asked if it can start the app.
    #[cfg(test)]
    pub(crate) fn has_looked(&self) -> impl Fn() -> bool + use<> {
        let shared = Arc::clone(&self.shared);
        move || shared.lock().can_start.is_some()
    }
}

impl Drop for Taps {
    fn drop(&mut self) {
        self.close();
    }
}

impl State {
    /// Whether the app's name is held.
    fn is_needed(&self, is_bus_started: bool) -> bool {
        !self.is_closed && (self.is_listening || is_bus_started)
    }
}

impl Shared {
    fn start(self: &Arc<Self>) {
        self.change(|state| {
            state.is_listening = true;
            state.listens += 1;
        });
        self.ensure_thread();
    }

    /// Changes what the app asks for, and has the thread and every wait look at it.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        change(&mut state);
        let waker = state.waker.take();
        drop(state);
        self.changed.notify_all();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn can_tell(self: &Arc<Self>) -> bool {
        let Some(app_id) = self.app_id() else {
            return false;
        };
        let state = self.lock();
        let (is_listening, can_start) = (state.is_listening, state.can_start);
        drop(state);
        if is_listening {
            return self.is_told();
        }
        can_start.unwrap_or_else(|| {
            let looked = line::look(&self.bus, app_id);
            self.lock().can_start = looked;
            looked.unwrap_or(false)
        })
    }

    /// Whether the app is told of a tap now. Just after its listen it waits for the bus, for at most
    /// [`MAX_STANDING_WAIT_MS`].
    fn is_told(self: &Arc<Self>) -> bool {
        let state = self.lock();
        let is_gone = state.is_listening && state.standing == Standing::Gone;
        drop(state);
        if is_gone {
            self.ensure_thread();
        }
        let is_awaited = |state: &mut State| {
            state.is_listening && state.has_thread && state.standing == Standing::Unknown
        };
        let time = Duration::from_millis(MAX_STANDING_WAIT_MS.into());
        let waited = self
            .changed
            .wait_timeout_while(self.lock(), time, is_awaited);
        let state = waited.unwrap_or_else(PoisonError::into_inner).0;
        state.is_listening && state.standing == Standing::Told
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The app's id. The host sets it after the app made its halves and before the app listens.
    fn app_id(&self) -> Option<&'static str> {
        self.test_id.or_else(framebind_portal::app_id)
    }

    /// Starts the thread when the name is to be held and there is none. An app that listens and has
    /// no id has no name on the bus, so it has no thread. One that the bus started waits for its id
    /// on the thread.
    fn ensure_thread(self: &Arc<Self>) {
        if self.app_id().is_none() && !self.is_bus_started {
            return;
        }
        let mut state = self.lock();
        if !state.is_needed(self.is_bus_started) || state.has_thread {
            return;
        }
        state.has_thread = true;
        state.standing = Standing::Unknown;
        drop(state);
        let shared = Arc::clone(self);
        let started = thread::Builder::new()
            .name(TAPS_THREAD.to_owned())
            .spawn(move || shared.run());
        if started.is_err() {
            let mut state = self.lock();
            state.has_thread = false;
            state.standing = Standing::Gone;
            drop(state);
            self.changed.notify_all();
        }
    }

    /// The thread's body: one connection after another, until the name is not to be held or there is
    /// no more to try.
    fn run(&self) {
        let mut returns = 0;
        loop {
            let listens = self.lock().listens;
            // A panic is a fault under this crate, in `zbus`, or the host's: the bus counts as lost.
            let mut end = caught(|| self.serve()).unwrap_or(End::Lost);
            if std::mem::take(&mut self.lock().had_name) {
                returns = 0;
            }
            if end == End::Lost && returns < MAX_RETURNS {
                self.set_standing(Standing::NotTold);
                let wait_ms = self.first_wait_ms << returns;
                returns += 1;
                match self.until_stopped(within(wait_ms, pending::<()>())) {
                    // The wait is over.
                    Ok(_) => continue,
                    Err(ended) => end = ended,
                }
            }
            let is_over = match end {
                End::Refused => self.leave(Standing::NotTold, listens),
                End::Lost => self.leave(Standing::Gone, listens),
                End::Stopped => self.leave_stopped(),
            };
            if is_over {
                return;
            }
            returns = 0;
        }
    }

    /// Serves the app's name over one connection, which has ended when this returns.
    fn serve(&self) -> End {
        let app_id = async {
            match self.test_id {
                Some(id) => Some(id),
                None => within(MAX_APP_ID_WAIT_MS, wait_for_app_id()).await,
            }
        };
        let app_id = match self.until_stopped(app_id) {
            Ok(Some(app_id)) => app_id,
            Ok(None) => return End::Refused,
            Err(end) => return end,
        };
        let connected = within(MAX_BUS_CALL_MS, line::connect(&self.bus));
        let connection = match self.until_stopped(connected) {
            Ok(Some(Some(connection))) => connection,
            Ok(_) => return End::Lost,
            Err(end) => return end,
        };
        let mut relay = Relay::new(&self.sink);
        let served = self.until_stopped(line::serve(&connection, app_id, self, &mut relay));
        // The sink keeps it for the next listener.
        relay.tell_waiting();
        let _ = caught(|| zbus::block_on(end_connection(connection)));
        served.unwrap_or_else(|end| end)
    }

    /// Runs `work` on this thread until it is done or the name is not to be held.
    fn until_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, End> {
        let stopped = async {
            self.stopped().await;
            Err(End::Stopped)
        };
        // Asked first each time, so that no flood of calls keeps the thread from its end.
        let work = stopped.or(async { Ok(work.await) });
        caught(|| zbus::block_on(work)).unwrap_or(Err(End::Lost))
    }

    /// Ready once the name is not to be held. What was known of it is over then.
    async fn stopped(&self) {
        poll_fn(|cx| {
            let own = cx.waker().clone();
            let mut state = self.lock();
            if !state.is_needed(self.is_bus_started) {
                state.standing = Standing::Unknown;
                return Poll::Ready(());
            }
            // Its drop runs code of the waker's, so it waits for the guard's end.
            let replaced = state.waker.replace(own);
            drop(state);
            drop(replaced);
            Poll::Pending
        })
        .await;
    }

    fn set_standing(&self, standing: Standing) {
        let mut state = self.lock();
        state.standing = standing;
        state.had_name |= standing == Standing::Told;
        drop(state);
        self.changed.notify_all();
    }

    fn set_can_start(&self, can_start: bool) {
        self.lock().can_start = Some(can_start);
    }

    /// Whether the thread ends with `standing`: it does unless the app began to listen again since
    /// it had listened `listens` times, which asks for a new look.
    fn leave(&self, standing: Standing, listens: u64) -> bool {
        #[cfg(test)]
        self.pause_at_leave();
        let mut state = self.lock();
        let is_asked_again = state.is_listening && state.listens != listens;
        state.has_thread = is_asked_again;
        state.standing = if is_asked_again {
            Standing::Unknown
        } else {
            standing
        };
        let waker = state.waker.take();
        drop(state);
        drop(waker);
        self.changed.notify_all();
        !is_asked_again
    }

    /// Whether the thread ends after a stop: it does unless the app listens again by now.
    fn leave_stopped(&self) -> bool {
        #[cfg(test)]
        self.pause_at_leave();
        let mut state = self.lock();
        state.has_thread = state.is_needed(self.is_bus_started);
        !state.has_thread
    }

    #[cfg(test)]
    fn pause_at_leave(&self) {
        let at_leave = self.at_leave.lock();
        // The guard is gone before the pause, which can install another.
        let pause = at_leave.unwrap_or_else(PoisonError::into_inner).take();
        if let Some(pause) = pause {
            pause();
        }
    }
}

/// Runs `body` and drops the payload of a panic in it (guideline 53).
fn caught<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}
