//! The watch of the desktop portal: which listen is current, and the one thread that serves it,
//! `framebind-connectivity`.
//!
//! `start` and `stop` run on the thread every half shares, so they only change the state under
//! its lock and wake the thread; none waits for it. The thread decides to end under that same
//! lock. A listen that finds the thread there is taken over by it: with the connection it has,
//! when the thread did not see the stop in between, else with a new one after the old one ended.
//! So a half has at most one thread and one connection of a watch.
//!
//! No callback and no drop of one runs under the lock.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::OnChange;
use framebind_portal::{Bus, connect, end_connection};
use framebind_text::unwind::drop_panic_payload;
use futures_lite::FutureExt;
use futures_lite::future::poll_fn;

use super::{follow, in_time};

/// The thread's name.
pub(super) const THREAD_NAME: &str = "framebind-connectivity";

/// What the source and the thread share.
#[derive(Default)]
pub(super) struct Watch {
    state: Mutex<WatchState>,
    /// Called on the thread when it saw a stop and its connection ended, before it decides to end.
    #[cfg(test)]
    pub(super) at_leave: Mutex<Option<Box<dyn Fn() + Send>>>,
}

#[derive(Default)]
struct WatchState {
    /// The number of the newest listen.
    newest: u64,
    /// `None` after a stop.
    listen: Option<Listen>,
    /// The thread runs and has not decided to end.
    has_thread: bool,
    /// Wakes the thread where it waits.
    waker: Option<Waker>,
}

#[derive(Clone)]
struct Listen {
    id: u64,
    on_change: OnChange,
}

/// How the thread's run over one connection ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// By a stop.
    Stopped,
    /// The bus went, or was never there.
    BusGone,
}

impl Watch {
    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, WatchState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `on_change` the current listen, served by the thread that runs or by a new one.
    /// [`PluginError::Missing`] when the system refuses the thread.
    pub(super) fn start(
        self: &Arc<Self>,
        bus: &Bus,
        on_change: OnChange,
    ) -> Result<(), PluginError> {
        let mut state = self.lock();
        state.newest += 1;
        let id = state.newest;
        let replaced = state.listen.replace(Listen { id, on_change });
        let is_running = std::mem::replace(&mut state.has_thread, true);
        let waker = state.waker.take();
        drop(state);
        drop(replaced);
        if is_running {
            if let Some(waker) = waker {
                waker.wake();
            }
            return Ok(());
        }
        let watch = Arc::clone(self);
        let bus = bus.clone();
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || watch.run(&bus));
        if thread.is_err() {
            let mut state = self.lock();
            state.has_thread = false;
            let refused = state.listen.take();
            drop(state);
            drop(refused);
            return Err(PluginError::Missing);
        }
        Ok(())
    }

    /// Ends the current listen, if any: the thread stops wherever it waits.
    pub(super) fn stop(&self) {
        let mut state = self.lock();
        let ended = state.listen.take();
        let waker = state.waker.take();
        drop(state);
        drop(ended);
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The thread's body: one connection after another, until no listen is left to serve.
    fn run(&self, bus: &Bus) {
        loop {
            let Some(served) = self.current() else {
                if self.leave(0) {
                    return;
                }
                continue;
            };
            let end = self.serve(bus);
            if end == End::BusGone {
                self.report_to(served, None);
            }
            #[cfg(test)]
            self.pause_at_leave();
            if self.leave(served) {
                return;
            }
        }
    }

    /// Follows the portal over one connection, which has ended when this returns: the bus holds no
    /// connection of a thread that ended or that starts over.
    fn serve(&self, bus: &Bus) -> End {
        let connection = match self.until_stopped(in_time(connect(bus))) {
            Ok(Some(connection)) => connection,
            Ok(None) => return End::BusGone,
            Err(end) => return end,
        };
        let end = match self.until_stopped(follow(&connection, self)) {
            Ok(()) => End::BusGone,
            Err(end) => end,
        };
        let _ = caught(|| zbus::block_on(end_connection(connection)));
        end
    }

    /// Runs `work` on this thread until it is done or a stop comes. A panic is a fault under this
    /// crate, in `zbus`: the watch reads as one with no bus.
    fn until_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, End> {
        let stopped = async {
            self.stopped().await;
            Err(End::Stopped)
        };
        let work = stopped.or(async { Ok(work.await) });
        caught(|| zbus::block_on(work)).unwrap_or(Err(End::BusGone))
    }

    /// The number of the current listen.
    fn current(&self) -> Option<u64> {
        self.lock().listen.as_ref().map(|listen| listen.id)
    }

    /// Decides, once the connection to serve listen `served` ended, whether the thread ends: it
    /// does with no listen, and when that listen is still the current one, whose bus is gone.
    fn leave(&self, served: u64) -> bool {
        let mut state = self.lock();
        let has_more = state
            .listen
            .as_ref()
            .is_some_and(|listen| listen.id != served);
        state.has_thread = has_more;
        !has_more
    }

    /// Reports `now` to the current listen and gives its number, 0 with none. On the thread.
    pub(super) fn report(&self, now: Option<Connectivity>) -> u64 {
        let Some(listen) = self.lock().listen.clone() else {
            return 0;
        };
        let _ = caught(|| (listen.on_change)(now));
        listen.id
    }

    /// Reports `now` when listen `id` is the current one.
    fn report_to(&self, id: u64, now: Option<Connectivity>) {
        if self.current() == Some(id) {
            self.report(now);
        }
    }

    /// Ready once there is no listen.
    async fn stopped(&self) {
        poll_fn(|cx| self.poll(cx, |listen| listen.is_none())).await;
    }

    /// Ready once a listen later than `told` is current, which has had no report.
    pub(super) async fn renewed(&self, told: u64) {
        poll_fn(|cx| self.poll(cx, |listen| listen.is_some_and(|listen| listen.id != told))).await;
    }

    /// Ready when `is_ready` says so of the current listen, else woken at the next start or stop.
    /// Both waits are polled by the thread's one `block_on`, so one waker serves them.
    fn poll(&self, cx: &Context<'_>, is_ready: impl Fn(Option<&Listen>) -> bool) -> Poll<()> {
        let mut state = self.lock();
        if is_ready(state.listen.as_ref()) {
            return Poll::Ready(());
        }
        match &mut state.waker {
            Some(waker) if waker.will_wake(cx.waker()) => {}
            slot => *slot = Some(cx.waker().clone()),
        }
        Poll::Pending
    }

    #[cfg(test)]
    fn pause_at_leave(&self) {
        let pause = self
            .at_leave
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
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
