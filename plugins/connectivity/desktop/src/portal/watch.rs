//! The watch of the desktop portal: which listen is current, and the one thread that serves it.
//!
//! `start` and `stop` run on the thread every half shares, so they only change the state under its
//! lock and wake the watch's thread. That thread decides to end under the same lock, so a listen
//! either finds a thread that serves it or starts one. There is at most one thread and one
//! connection. No callback runs or drops under the lock.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::OnChange;
use framebind_portal::{Bus, block_on, connect, end_connection};
use framebind_text::unwind::drop_panic_payload;
use futures_lite::FutureExt;
use futures_lite::future::poll_fn;

use super::{follow, in_time};

pub(super) const THREAD_NAME: &str = "framebind-connectivity";

#[derive(Default)]
pub(super) struct Watch {
    state: Mutex<WatchState>,
    /// Called on the thread after its connection ended, before it decides to end.
    #[cfg(test)]
    pub(super) at_leave: Mutex<Option<Box<dyn Fn() + Send>>>,
}

#[derive(Default)]
struct WatchState {
    newest: u64,
    /// `None` after a stop.
    listen: Option<Listen>,
    has_thread: bool,
    waker: Option<Waker>,
}

#[derive(Clone)]
struct Listen {
    id: u64,
    on_change: OnChange,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Stopped,
    /// Also when there was never one.
    BusGone,
}

impl Watch {
    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, WatchState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `on_change` the current listen, served by the running thread or by a new one.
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

    /// Follows the portal over one connection, which has ended when this returns.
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
        let _ = caught(|| block_on(end_connection(connection)));
        end
    }

    /// Runs `work` until it is done or a stop comes. A panic can only be a fault in `zbus` below,
    /// and reads as a lost bus.
    fn until_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, End> {
        let stopped = async {
            self.stopped().await;
            Err(End::Stopped)
        };
        let work = stopped.or(async { Ok(work.await) });
        caught(|| block_on(work)).unwrap_or(Err(End::BusGone))
    }

    fn current(&self) -> Option<u64> {
        self.lock().listen.as_ref().map(|listen| listen.id)
    }

    /// Decides, once the connection that served listen `served` ended, whether the thread ends. It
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

    /// Reports `now` to the current listen and returns its number, 0 with none.
    pub(super) fn report(&self, now: Option<Connectivity>) -> u64 {
        let Some(listen) = self.lock().listen.clone() else {
            return 0;
        };
        let _ = caught(|| (listen.on_change)(now));
        listen.id
    }

    fn report_to(&self, id: u64, now: Option<Connectivity>) {
        if self.current() == Some(id) {
            self.report(now);
        }
    }

    async fn stopped(&self) {
        poll_fn(|cx| self.poll(cx, |listen| listen.is_none())).await;
    }

    /// Ready once a listen other than `told` is current, which has had no report.
    pub(super) async fn renewed(&self, told: u64) {
        poll_fn(|cx| self.poll(cx, |listen| listen.is_some_and(|listen| listen.id != told))).await;
    }

    /// Ready when `is_ready` says so of the current listen, else woken at the next start or stop.
    /// The thread's one `block_on` polls both waits, so one waker serves them.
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

/// `None` after a panic in `body`.
fn caught<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}
