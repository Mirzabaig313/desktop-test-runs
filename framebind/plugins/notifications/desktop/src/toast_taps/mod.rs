//! The app's place in Windows where a tap on a toast arrives: when its class is served, and what a
//! call of it does.
//!
//! **The way of a tap.** Windows makes an object of the class that the app's key in the registry
//! names, and calls it with the toast's launch text. Where no program serves the class it starts the
//! one that the key names, and waits for the class: 60 seconds ("LocalServer32", Microsoft's page).
//!
//! **When the class is served.** From the half's making where the app's keys are there, and else from
//! the first post, which writes them, until the close. It does not matter whether the app listens or
//! who started it: a class that a running app does not serve has Windows start a second copy for a
//! tap, and an app that Windows started can stay locked for longer than Windows waits. Until the app
//! listens the engine's [`TapSink`] keeps the newest tap.
//!
//! **What it costs:** as the app starts, the thread `framebind-notice-class`, which waits for the
//! app id that the host sets, reads the registry, and for an app that never posted ends there. Where
//! it serves the class it loads COM. At rest nothing of the half's runs; COM's own threads wait for a
//! call.
//!
//! **Any program of the user can call the class.** What it reaches is two numbers in range, or
//! nothing, and the app's window: [`read_launch`].
//!
//! **A call is answered at once.** It comes on a thread of COM's, which only leaves the numbers. The
//! thread `framebind-notice-taps` tells the engine and raises the window, at most once in
//! [`MIN_TAP_INTERVAL_MS`]. It is there from a tap to its telling, and one at most.
//!
//! One lock guards the state. No call of Windows', of the sink's or of a door's runs under it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use framebind_plugin_notifications::platform::TapSink;
use framebind_text::unwind::drop_panic_payload;

use crate::toast_rules::identity::{AppId, ClassId, own_class};
use crate::toast_rules::launch::read_launch;
use crate::toast_surface::Toasts;

mod turns;

use turns::{Tapped, Turns};

/// The thread that serves the class as the app starts.
const CLASS_THREAD: &str = "framebind-notice-class";

/// The thread that tells a tap.
const TAPS_THREAD: &str = "framebind-notice-taps";

/// The longest the first of the two waits for the app id, in milliseconds. The host sets it as the
/// app starts. Past it the class is served from the next post or listen on.
const MAX_APP_ID_WAIT_MS: u32 = 10_000;

/// The first wait between two looks for the app id, in milliseconds. Each later one is twice as
/// long, up to the second of the two.
const FIRST_LOOK_WAIT_MS: u32 = 10;
const MAX_LOOK_WAIT_MS: u32 = 100;

/// The longest a call waits while another thread has the class served, in milliseconds.
const MAX_SERVE_WAIT_MS: u32 = 1_000;

/// Where Windows' call for a tap goes. Any thread.
pub(crate) trait TapDoor: Send + Sync + 'static {
    /// A tap came with this launch text, empty for none. Waits for nothing. False once the half
    /// closed: the tap does nothing then.
    fn knock(self: Arc<Self>, launch: &[u16]) -> bool;

    /// Whether the half has not closed.
    fn is_open(&self) -> bool;
}

/// A class that Windows serves for this program, until it is taken back by this number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ServedClass(pub(crate) u32);

/// The app's taps. Dropped, it closes.
pub(crate) struct Taps<T: Toasts> {
    shared: Arc<Shared<T>>,
}

struct Shared<T> {
    toasts: Arc<T>,
    sink: TapSink,
    /// The start of the clock that the turns are counted by.
    made_at: Instant,
    state: Mutex<State>,
    /// Told when a class is served or not, and at the close.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    served: Option<(ClassId, ServedClass)>,
    /// A thread has the class served now.
    is_serving: bool,
    has_class_thread: bool,
    turns: Turns,
    has_taps_thread: bool,
    is_closed: bool,
}

/// What is so while a thread works, put right when this drops, by a panic too.
struct Ends<'a, T> {
    shared: &'a Shared<T>,
    end: fn(&mut State),
}

impl<T> Drop for Ends<'_, T> {
    fn drop(&mut self) {
        (self.end)(&mut self.shared.lock());
        self.shared.changed.notify_all();
    }
}

impl<T: Toasts> Taps<T> {
    /// The taps of the app, for `sink`. The class is served as soon as the host set the app id, where
    /// the app has its keys.
    pub(crate) fn new(toasts: Arc<T>, sink: TapSink) -> Taps<T> {
        let taps = Taps {
            shared: Arc::new(Shared {
                toasts,
                sink,
                made_at: Instant::now(),
                state: Mutex::default(),
                changed: Condvar::new(),
            }),
        };
        taps.begin();
        taps
    }

    /// Has the class served by a thread of its own, unless it is or one is about to. Waits for
    /// nothing.
    pub(crate) fn begin(&self) {
        let mut state = self.shared.lock();
        if state.is_closed || state.has_class_thread || state.served.is_some() {
            return;
        }
        state.has_class_thread = true;
        drop(state);
        let shared = Arc::clone(&self.shared);
        let started = start_thread(CLASS_THREAD, move || shared.serve_at_start());
        if !started {
            self.shared.lock().has_class_thread = false;
        }
    }

    /// Whether Windows brings this program the taps on the app's toasts: the app's keys are there and
    /// their class is served. It is served now if it was not.
    pub(crate) fn serve(&self, app: &AppId) -> bool {
        self.shared.serve(app)
    }

    /// Whether a tap on a toast of the app's tells its place. It does before the first notification too:
    /// that one writes the keys, or fails.
    pub(crate) fn can_tell(&self, app: &AppId) -> bool {
        if own_class(&*self.shared.toasts, app).is_none() {
            return self.shared.is_open();
        }
        self.serve(app)
    }

    /// No tap is told from now on, and the class is taken back. Waits for no call that runs.
    pub(crate) fn close(&self) {
        let mut state = self.shared.lock();
        state.is_closed = true;
        let served = state.served.take();
        drop(state);
        self.shared.changed.notify_all();
        if let Some((_, served)) = served {
            self.shared.toasts.revoke(served);
        }
    }
}

impl<T: Toasts> Drop for Taps<T> {
    fn drop(&mut self) {
        self.close();
    }
}

impl<T> Shared<T> {
    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits while `is_so` and for `time` at most.
    fn wait_while<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        time: Duration,
        is_so: impl FnMut(&mut State) -> bool,
    ) -> MutexGuard<'a, State> {
        let waited = self.changed.wait_timeout_while(state, time, is_so);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }
}

impl<T: Toasts> Shared<T> {
    /// The class thread's body.
    fn serve_at_start(self: &Arc<Self>) {
        let _ends = Ends {
            shared: self,
            end: |state| state.has_class_thread = false,
        };
        let (mut waited_ms, mut wait_ms) = (0, FIRST_LOOK_WAIT_MS);
        loop {
            if let Some(app_id) = self.toasts.app_id() {
                if let Some(app) = AppId::checked(&app_id) {
                    self.serve(&app);
                }
                return;
            }
            let wait = Duration::from_millis(wait_ms.into());
            let state = self.wait_while(self.lock(), wait, |state| !state.is_closed);
            waited_ms += wait_ms;
            if state.is_closed || waited_ms >= MAX_APP_ID_WAIT_MS {
                return;
            }
            wait_ms = (wait_ms * 2).min(MAX_LOOK_WAIT_MS);
        }
    }

    fn serve(self: &Arc<Self>, app: &AppId) -> bool {
        let Some(class) = own_class(&*self.toasts, app) else {
            return false;
        };
        let time = Duration::from_millis(MAX_SERVE_WAIT_MS.into());
        let mut state = self.wait_while(self.lock(), time, |state| {
            state.is_serving && !state.is_closed
        });
        if state.is_closed || state.is_serving {
            return false;
        }
        if state.served.is_some_and(|(served, _)| served == class) {
            return true;
        }
        state.is_serving = true;
        let replaced = state.served.take();
        drop(state);
        let ends = Ends {
            shared: self,
            end: |state| state.is_serving = false,
        };
        if let Some((_, replaced)) = replaced {
            self.toasts.revoke(replaced);
        }
        let served = self.toasts.serve(class, Arc::clone(self) as _);
        let is_kept = served.is_ok_and(|served| self.keep(class, served));
        drop(ends);
        is_kept
    }

    /// Files a class that is served now, or takes it back when the half closed meanwhile.
    fn keep(&self, class: ClassId, served: ServedClass) -> bool {
        let mut state = self.lock();
        if !state.is_closed {
            state.served = Some((class, served));
            return true;
        }
        drop(state);
        self.toasts.revoke(served);
        false
    }

    /// The taps thread's body: a turn for what was asked, and it ends when nobody asked since.
    fn run_turns(&self) {
        let ran = catch_unwind(AssertUnwindSafe(|| {
            while let Some(tap) = self.next_turn() {
                self.tell(tap);
                self.toasts.raise_window();
            }
        }));
        if let Err(payload) = ran {
            // `next_turn` does this under the lock as the thread ends well: another one can be
            // there by now.
            self.lock().has_taps_thread = false;
            drop_panic_payload(payload);
        }
    }

    fn tell(&self, tap: Option<Tapped>) {
        if let Some((id, place)) = tap {
            self.sink.tell(id.number().into(), place.number().into());
        }
    }

    /// Waits for the next turn, and gives the tap to tell in it; `None` when there is none, and then
    /// the next tap starts a thread again.
    fn next_turn(&self) -> Option<Option<Tapped>> {
        let mut state = self.lock();
        loop {
            let now = self.made_at.elapsed();
            let left = state.turns.left(now).filter(|_| !state.is_closed);
            let Some(left) = left else {
                state.has_taps_thread = false;
                return None;
            };
            if left.is_zero() {
                return Some(state.turns.begin(now));
            }
            state = self.wait_while(state, left, |state| !state.is_closed);
        }
    }
}

impl<T: Toasts> TapDoor for Shared<T> {
    fn knock(self: Arc<Self>, launch: &[u16]) -> bool {
        let tap = read_launch(launch);
        let mut state = self.lock();
        if state.is_closed {
            return false;
        }
        state.turns.ask(tap);
        if std::mem::replace(&mut state.has_taps_thread, true) {
            return true;
        }
        drop(state);
        let shared = Arc::clone(&self);
        if start_thread(TAPS_THREAD, move || shared.run_turns()) {
            return true;
        }
        // With no thread to be had the numbers are told from here, and the window stays.
        let mut state = self.lock();
        state.has_taps_thread = false;
        let tap = state.turns.begin(self.made_at.elapsed());
        drop(state);
        self.tell(tap);
        true
    }

    fn is_open(&self) -> bool {
        !self.lock().is_closed
    }
}

/// Whether the system started a thread for `body`. A panic in it ends there (guideline 53).
fn start_thread(name: &str, body: impl FnOnce() + Send + 'static) -> bool {
    let caught = move || {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(body)) {
            drop_panic_payload(payload);
        }
    };
    let thread = thread::Builder::new().name(name.to_owned());
    thread.spawn(caught).is_ok()
}

#[cfg(test)]
mod tests;
