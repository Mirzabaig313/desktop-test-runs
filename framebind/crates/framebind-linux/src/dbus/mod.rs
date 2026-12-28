//! The D-Bus client: reads the desktop's settings from the settings portal and follows the
//! session's lock.
//!
//! All of it runs on one thread, `framebind-dbus`. Its connections are made again when they are
//! lost. Values reach the UI thread through a [`SettingsSlot`], which keeps only the latest of each
//! and wakes the loop once. Without a bus or a portal the app keeps the defaults.
//!
//! Values are decoded inside a panic guard, so a panic loses only that value. Log lines are fixed
//! words and never contain a value, a key or an error's text.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::thread::JoinHandle;
use std::time::Duration;

use framebind_host::boundary::guard_callback;
#[cfg(test)]
use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::Log;
#[cfg(test)]
use framebind_host::surface::SurfaceWindow;

mod locks;
mod settings;

use locks::{LockSource, SessionLocks};
use settings::{Decoded, PortalValue, SystemSettings, decode};

#[cfg(target_os = "linux")]
mod following;
#[cfg(all(fuzzing, target_os = "linux"))]
pub mod fuzz_entry;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod session;

pub(crate) const THREAD_NAME: &str = "framebind-dbus";
/// Logged when the bus gave no settings.
pub(crate) const DEFAULTS_LINE: &str = "settings=defaults";
/// Logged once when the system bus is missing, silent or lost. No lock is heard from
/// `systemd-logind` until it is back.
#[cfg(target_os = "linux")]
pub(crate) const SYSTEM_BUS_LINE: &str = "dbus_error=SystemBusLost";
/// Logged once when the session bus is lost: no settings changes, and no lock from a screen saver.
#[cfg(target_os = "linux")]
pub(crate) const SESSION_BUS_LINE: &str = "dbus_error=SessionBusLost";
/// Logged once when there is no `systemd-logind`, or none that knows this process's session.
#[cfg(target_os = "linux")]
pub(crate) const NO_LOGIND_LINE: &str = "dbus_error=NoLogind";
/// Logged once per key for a value of the wrong type.
pub(crate) const REFUSED_LINE: &str = "warning=DbusValueRefused";
/// Logged when the thread did not end within the close's wait.
pub(crate) const CLOSE_LATE_LINE: &str = "dbus_error=CloseLate";
/// The entry name in the guard's `panic=` line.
const GUARD_ENTRY: &str = "dbus";
/// How long the close waits for the thread. Longer than `following::END_BOUND_MS`, the thread's
/// only wait that the stop does not end.
#[cfg(target_os = "linux")]
const CLOSE_WAIT: Duration = Duration::from_millis(500);
/// How long the start waits for the first settings, so the first frame has the user's colours.
/// Enough for a running portal, and short enough that one the bus has to start does not delay the
/// window noticeably.
#[cfg_attr(
    not(target_os = "linux"),
    expect(dead_code, reason = "the Linux start waits with it")
)]
pub(crate) const FIRST_SETTINGS_WAIT: Duration = Duration::from_millis(150);

/// Ignores poison: only plain values are behind these locks.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passes the latest settings to the UI thread. The D-Bus thread may be the last to drop it.
pub(crate) struct SettingsSlot {
    state: Mutex<SlotState>,
    /// Signalled when the first read is done.
    first_read: Condvar,
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct SlotState {
    settings: SystemSettings,
    /// A value changed since the last [`SettingsSlot::take`].
    fresh: bool,
    /// The last lock or unlock that was not taken yet.
    session_lock: Option<bool>,
    /// The wake hook was called since the last take.
    wake_owed: bool,
    /// Also set when there will be no first read.
    first_read_done: bool,
    closed: bool,
}

impl SettingsSlot {
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Arc<SettingsSlot> {
        Arc::new(SettingsSlot {
            state: Mutex::new(SlotState::default()),
            first_read: Condvar::new(),
            wake,
        })
    }

    /// Runs `update`, and wakes the UI thread if it returns true and no wake is owed. Does nothing
    /// after the close.
    fn update(&self, update: impl FnOnce(&mut SlotState) -> bool) {
        let mut state = lock(&self.state);
        if state.closed || !update(&mut state) {
            return;
        }
        let was_owed = std::mem::replace(&mut state.wake_owed, true);
        drop(state);
        if !was_owed {
            (self.wake)();
        }
    }

    fn send(&self, change: settings::Change) {
        self.update(|state| {
            let before = state.settings;
            state.settings.take(change);
            let changed = state.settings != before;
            state.fresh |= changed;
            changed
        });
    }

    /// A repeated lock counts too, because the user's input may have ended the last one.
    fn send_session_lock(&self, locked: bool) {
        self.update(|state| {
            state.session_lock = Some(locked);
            true
        });
    }

    /// The last lock or unlock since the previous call. Call [`SettingsSlot::take`] first, which
    /// allows the next wake.
    pub(crate) fn take_session_lock(&self) -> Option<bool> {
        lock(&self.state).session_lock.take()
    }

    /// The settings, if one changed since the last take.
    pub(crate) fn take(&self) -> Option<SystemSettings> {
        let mut state = lock(&self.state);
        state.wake_owed = false;
        std::mem::take(&mut state.fresh).then_some(state.settings)
    }

    /// Takes the settings and applies them. True if one changed.
    #[cfg(test)]
    pub(crate) fn apply<W: SurfaceWindow, I: ShellInput>(&self, driver: &mut Driver<W, I>) -> bool {
        self.take().is_some_and(|settings| settings.apply(driver))
    }

    /// Ends the wait for the first read.
    fn first_read_done(&self) {
        lock(&self.state).first_read_done = true;
        self.first_read.notify_all();
    }

    /// Waits at most `bound` and returns whether the first read is done.
    pub(crate) fn wait_first_read(&self, bound: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .first_read
            .wait_timeout_while(state, bound, |state| !state.first_read_done)
            .unwrap_or_else(PoisonError::into_inner);
        state.first_read_done
    }

    /// Drops later values and ends the wait for the first read.
    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        state.first_read_done = true;
        drop(state);
        self.first_read.notify_all();
    }
}

/// Tells the thread that the host closes. Can be awaited or waited for.
#[derive(Default)]
pub(crate) struct Stop {
    state: Mutex<StopState>,
    fired: Condvar,
}

#[derive(Default)]
struct StopState {
    fired: bool,
    waker: Option<Waker>,
}

impl Stop {
    /// Wakes after the lock is released.
    fn fire(&self) {
        let waker = {
            let mut state = lock(&self.state);
            state.fired = true;
            state.waker.take()
        };
        self.fired.notify_all();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Ready once the stop fired.
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "awaited by the bus code")
    )]
    pub(crate) async fn fired(&self) {
        std::future::poll_fn(|cx| {
            let mut state = lock(&self.state);
            if state.fired {
                return Poll::Ready(());
            }
            match &mut state.waker {
                Some(waker) if waker.will_wake(cx.waker()) => {}
                slot => *slot = Some(cx.waker().clone()),
            }
            Poll::Pending
        })
        .await;
    }

    #[cfg(test)]
    pub(crate) fn wait(&self) {
        let mut state = lock(&self.state);
        while !state.fired {
            state = self
                .fired
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// What the thread reports to.
pub(crate) struct Client {
    slot: Arc<SettingsSlot>,
    errors: Log,
    defaults_logged: AtomicBool,
    /// The keys whose refused value was logged, by [`settings::key_bit`].
    refused_keys: AtomicU16,
    session_locks: Mutex<SessionLocks>,
    /// The lines already logged by `log_once`.
    #[cfg(target_os = "linux")]
    lost_lines: Mutex<Vec<&'static str>>,
}

impl Client {
    fn new(slot: Arc<SettingsSlot>, errors: Log) -> Client {
        Client {
            slot,
            errors,
            defaults_logged: AtomicBool::new(false),
            refused_keys: AtomicU16::new(0),
            session_locks: Mutex::new(SessionLocks::default()),
            #[cfg(target_os = "linux")]
            lost_lines: Mutex::default(),
        }
    }

    /// Decodes a value and passes it on. A value of the wrong type is logged once per key, so a
    /// hostile peer cannot flood the log.
    pub(crate) fn value(&self, namespace: &str, key: &str, value: &PortalValue) {
        self.guarded(|| match decode(namespace, key, value) {
            Decoded::Change(change) => self.slot.send(change),
            Decoded::Unknown => {}
            Decoded::Refused => self.refused(namespace, key),
        });
    }

    /// Must be called inside [`Client::guarded`].
    pub(crate) fn session_locked(&self, source: LockSource, locked: bool) {
        let told = lock(&self.session_locks).says(source, locked);
        if let Some(locked) = told {
            self.slot.send_session_lock(locked);
        }
    }

    fn refused(&self, namespace: &str, key: &str) {
        // `decode` refuses only known keys, and each of those has a bit.
        let Some(bit) = settings::key_bit(namespace, key).map(|bit| 1u16 << bit) else {
            return;
        };
        if self.refused_keys.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            (self.errors)(REFUSED_LINE);
        }
    }

    pub(crate) fn first_read_done(&self) {
        self.slot.first_read_done();
    }

    /// There are no settings for now: logs [`DEFAULTS_LINE`] once and ends the wait for the first
    /// read.
    pub(crate) fn unavailable(&self) {
        if !self.defaults_logged.swap(true, Ordering::AcqRel) {
            (self.errors)(DEFAULTS_LINE);
        }
        self.first_read_done();
    }

    /// Runs `body`. A panic is logged and goes no further.
    pub(crate) fn guarded(&self, body: impl FnOnce()) {
        guard_callback(&*self.errors, GUARD_ENTRY, (), body);
    }
}

/// The `framebind-dbus` thread. Dropping it closes it.
pub(crate) struct DbusThread {
    slot: Arc<SettingsSlot>,
    stop: Arc<Stop>,
    ended: std::sync::mpsc::Receiver<()>,
    handle: Option<JoinHandle<()>>,
    errors: Log,
    close_wait: Duration,
}

impl DbusThread {
    /// Runs `body` on the thread. It must return once the [`Stop`] fires. If the thread cannot
    /// start, the app keeps the defaults.
    pub(crate) fn spawn(
        slot: Arc<SettingsSlot>,
        errors: Log,
        close_wait: Duration,
        body: impl FnOnce(&Client, &Stop) + Send + 'static,
    ) -> DbusThread {
        let stop = Arc::new(Stop::default());
        let (ended_tx, ended) = std::sync::mpsc::sync_channel(1);
        let client = Client::new(Arc::clone(&slot), errors.clone());
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                // Signals the end also when `body` unwinds past the guard.
                let _ended = Ended(ended_tx, Arc::clone(&client.slot));
                client.guarded(|| body(&client, &thread_stop));
            });
        let handle = handle
            .inspect_err(|_| {
                errors(DEFAULTS_LINE);
                slot.first_read_done();
            })
            .ok();
        DbusThread {
            slot,
            stop,
            ended,
            handle,
            errors,
            close_wait,
        }
    }

    /// Closes the slot, fires the stop and waits at most `close_wait`. A thread that takes longer
    /// is left to end on its own.
    pub(crate) fn close(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        self.slot.close();
        self.stop.fire();
        match self.ended.recv_timeout(self.close_wait) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                // Does not wait: the thread has left its body.
                let _ = handle.join();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (self.errors)(CLOSE_LATE_LINE),
        }
    }
}

impl Drop for DbusThread {
    fn drop(&mut self) {
        self.close();
    }
}

/// Signals on drop that the thread has left its body, and ends the wait for the first read.
struct Ended(std::sync::mpsc::SyncSender<()>, Arc<SettingsSlot>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.1.first_read_done();
        // The channel has room for this one message. The receiver may be gone.
        let _ = self.0.try_send(());
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn start(slot: Arc<SettingsSlot>, errors: Log) -> DbusThread {
    DbusThread::spawn(slot, errors, CLOSE_WAIT, portal::serve)
}

#[cfg(test)]
mod tests;
