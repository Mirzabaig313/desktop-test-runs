//! The decisions of a connectivity half: what a `state` call answers, when the source runs, and
//! which report becomes an event.
//!
//! One lock guards which watch is current, what it reported and sent, and whether an event is being
//! sent. The source and the event's send run with it free, so a platform whose stop waits for a
//! running change callback does not deadlock.
//!
//! Each listen is a watch with its own number, which its callback carries. A callback sends only
//! while its watch is current, and the end of a watch waits for the event being sent. So no event
//! of an ended watch goes out after a later listen began.

use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};

use super::{CHANGED, STATE, read_state_request, write_state};
use crate::{CHANNEL, Connectivity};

/// What a [`NetworkSource`] calls with the network's state, from any thread, or with `None` when
/// the platform no longer knows it. It blocks only while an earlier event is being sent.
///
/// `None` sends no event: the app's signal keeps its last value, and a `state` call answers
/// [`PluginError::Missing`] until the next known state. A known state equal to the last one sent
/// sends nothing either. A report after the source's stop does nothing.
pub type OnChange = Arc<dyn Fn(Option<Connectivity>) + Send + Sync>;

/// The platform's default network, as [`ConnectivityEngine`] reads and watches it.
///
/// The engine calls `start` and `stop` in turn, never two at once: at most one start is in effect,
/// and `stop` runs only after a `start` that returned `Ok`.
///
/// `start` and `stop` run on the host's one `framebind-plugin-control` thread, which every half of
/// the app shares. They must return promptly and wait for no I/O and no other process. A source
/// that needs either, such as a D-Bus call, does it on a thread of its own and reports through the
/// callback.
///
/// They may wait for a running change callback, as Windows' `CancelMibChangeNotify2` does: the
/// engine holds no lock that a callback takes while it calls the source. A callback must never call
/// `stop`, or wait for a thread that does.
pub trait NetworkSource: Send + Sync + 'static {
    /// The network's state now, on the thread of a `state` call. It may block, for a time the
    /// source bounds: later calls wait for it.
    ///
    /// # Errors
    ///
    /// The error is the call's answer: [`PluginError::Missing`] where the platform has no answer,
    /// so the app reads "not known" rather than "offline".
    fn read(&self) -> Result<Connectivity, PluginError>;

    /// Starts reporting: `on_change` with the state now, once the platform answers, and then at
    /// each change, or with `None` when the platform has no answer or stops having one. It may be
    /// called from any thread and before this returns. The source may repeat a state.
    ///
    /// Reports must come one at a time, the newest last, as the engine cannot tell which of two is
    /// newer. A source whose platform can run two callbacks at once reads the state and reports it
    /// under a lock of its own, which `stop` never takes.
    ///
    /// # Errors
    ///
    /// The platform refused the registration: nothing was started, the engine watches nothing until
    /// the next listen, and `state` calls [`read`](NetworkSource::read). A source that learns later
    /// that the platform has no answer returns `Ok` and reports `None`.
    fn start(&self, on_change: OnChange) -> Result<(), PluginError>;

    /// Ends what `start` began. A callback that still runs, or comes later, sends nothing.
    ///
    /// A source that is dropped with a start in effect must end it itself: a host whose control
    /// thread cannot start drops the half with no close.
    fn stop(&self);
}

/// A [`PlatformHalf`] over a [`NetworkSource`]. A platform's half forwards its calls and hooks to
/// it.
///
/// - A [`STATE`] call answers the last report while the app listens, and [`PluginError::Missing`]
///   when that was `None`. Before the first report, and while the app does not listen, it answers
///   one [`NetworkSource::read`]. A report that comes during that read is newer and is the answer.
/// - `listen` starts the source. `unlisten` and `close` stop it.
/// - A known state reported while the app listens sends [`CHANGED`] when it differs from the last
///   one sent. The first after each listen is always sent.
///
/// `Debug` shows whether it watches, never the network's state.
pub struct ConnectivityEngine<S> {
    source: S,
    watches: Arc<Watches>,
}

impl<S: NetworkSource> ConnectivityEngine<S> {
    /// An engine over `source`. It runs nothing until the first call or listen.
    pub fn new(source: S) -> ConnectivityEngine<S> {
        ConnectivityEngine {
            source,
            watches: Arc::default(),
        }
    }

    fn state(&self) -> Result<Connectivity, PluginError> {
        if let Some(reported) = self.watches.reported() {
            return reported.ok_or(PluginError::Missing);
        }
        let read = self.source.read();
        match self.watches.reported() {
            Some(reported) => reported.ok_or(PluginError::Missing),
            None => read,
        }
    }

    fn stop_watching(&self) {
        if self.watches.end() {
            self.source.stop();
        }
    }
}

/// `listen`, `unlisten` and `close` come one at a time, on the host's control thread.
impl<S: NetworkSource> PlatformHalf for ConnectivityEngine<S> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn call(&self, call: HalfCall) {
        let answer = match call.method() {
            STATE => read_state_request(call.payload())
                .and_then(|()| self.state())
                .map(write_state),
            _ => Err(PluginError::UnknownMethod),
        };
        call.reply(answer);
    }

    fn listen(&self, events: HalfEvents) {
        let Some(id) = self.watches.begin() else {
            return;
        };
        let unstarted = EndOnDrop(&self.watches);
        let watches = Arc::clone(&self.watches);
        let started = self
            .source
            .start(Arc::new(move |state| watches.report(id, state, &events)));
        if started.is_ok() {
            std::mem::forget(unstarted);
        }
    }

    fn unlisten(&self) {
        self.stop_watching();
    }

    fn close(&self) {
        self.stop_watching();
    }
}

impl<S> fmt::Debug for ConnectivityEngine<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let watching = self.watches.lock().current.is_some();
        f.debug_struct("ConnectivityEngine")
            .field("watching", &watching)
            .finish_non_exhaustive()
    }
}

/// Ends a watch whose source did not start, by an error or a panic. There is nothing to stop.
struct EndOnDrop<'a>(&'a Watches);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Holds no source, so a callback the platform keeps does not keep the source alive.
#[derive(Default)]
struct Watches {
    state: Mutex<WatchState>,
    sent: Condvar,
    /// Told when a thread is about to wait for the event being sent.
    #[cfg(test)]
    waiting: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

#[derive(Default)]
struct WatchState {
    /// The number of the newest watch. A callback of an earlier one sends nothing.
    newest: u64,
    /// `None` while the app does not listen.
    current: Option<Watch>,
    /// A callback is sending an event, with the lock free.
    sending: bool,
}

struct Watch {
    id: u64,
    /// `None` before the first report, `Some(None)` for "not known".
    reported: Option<Option<Connectivity>>,
    /// The state of the last event. A report of "not known" leaves it, so the state the app already
    /// has is not sent again after it.
    sent: Option<Connectivity>,
}

impl Watches {
    /// A poisoned lock is taken over: no code of a source or a host runs under it, so the state is
    /// whole.
    fn lock(&self) -> MutexGuard<'_, WatchState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a new watch the current one and returns its number. `None` when one is current
    /// already.
    fn begin(&self) -> Option<u64> {
        let mut state = self.lock();
        if state.current.is_some() {
            return None;
        }
        state.newest += 1;
        let id = state.newest;
        state.current = Some(Watch {
            id,
            reported: None,
            sent: None,
        });
        Some(id)
    }

    /// The current watch's last report, `Some(None)` for "not known". `None` with no watch or
    /// before its first report.
    fn reported(&self) -> Option<Option<Connectivity>> {
        self.lock().current.as_ref()?.reported
    }

    /// Ends the current watch and waits for its event being sent: none goes out after this returns.
    /// Returns whether there was a watch.
    fn end(&self) -> bool {
        let mut state = self.lock();
        let ended = state.current.take().is_some();
        drop(self.wait_until_sent(state));
        ended
    }

    /// Keeps `now` when watch `id` is current, and sends a known state that is not the last one
    /// sent.
    fn report(&self, id: u64, now: Option<Connectivity>, events: &HalfEvents) {
        let mut state = self.wait_until_sent(self.lock());
        let Some(watch) = state.current.as_mut().filter(|watch| watch.id == id) else {
            return;
        };
        watch.reported = Some(now);
        let Some(now) = now.filter(|now| watch.sent != Some(*now)) else {
            return;
        };
        watch.sent = Some(now);
        state.sending = true;
        drop(state);
        let _sending = Sending(self);
        events.emit(CHANGED, write_state(now));
    }

    fn wait_until_sent<'a>(
        &'a self,
        state: MutexGuard<'a, WatchState>,
    ) -> MutexGuard<'a, WatchState> {
        #[cfg(test)]
        if state.sending {
            self.at_wait();
        }
        self.sent
            .wait_while(state, |state| state.sending)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marks the event as sent when it drops, also after a panic.
struct Sending<'a>(&'a Watches);

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.lock().sending = false;
        self.0.sent.notify_all();
    }
}

#[cfg(test)]
impl Watches {
    fn at_wait(&self) {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(waiting) = waiting.as_ref() {
            let _ = waiting.send(());
        }
    }
}

#[cfg(test)]
impl<S> ConnectivityEngine<S> {
    /// Sends on `to` each time a thread is about to wait for the event being sent.
    pub(super) fn tell_when_waiting(&self, to: std::sync::mpsc::Sender<()>) {
        *self
            .watches
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(to);
    }
}
