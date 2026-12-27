//! The Linux host's D-Bus client: the settings portal's values reach
//! `Env`, and the session's lock the app's place (`crate::background`), from one thread,
//! `framebind-dbus`, which the host starts before its window and ends with its close.
//!
//! The thread (Linux only, `portal`) connects to the session bus, reads the portal's keys
//! ([`settings::PORTAL_KEYS`]) and the power-saver property, then follows `SettingChanged` and
//! the property's changes. Beside that it follows who says that the session is locked ([`locks`]),
//! on the session bus and on a connection to the system bus (Linux only, `session`). It runs `zbus` on its own executor inside `zbus::block_on`, with no
//! executor thread of `zbus`'s, and every wait but the end of its connection races the host's
//! [`Stop`], so the close ends it wherever it waits, a bus that never answers included. The end of
//! the connection takes at most 250 ms. A start that has no answer within its
//! bound, or no bus or portal at all, logs [`DEFAULTS_LINE`] once: the app
//! keeps the defaults. The thread ends by itself once neither bus is left.
//!
//! What the thread hands the UI thread is one [`SettingsSlot`]: the latest value of each setting,
//! the last word on the session's lock and a wake owed, under one lock. A value replaces the one before it, so the slot is bounded
//! by the number of settings; the first value since the UI thread last took the slot calls the
//! wake hook once (rule 52). The UI thread takes the slot after a wake and writes it into
//! `HostCore` ([`SystemSettings::apply`]), and the button layout into the window's frame. The
//! close closes the slot first, so a value that comes after it reaches nothing.
//!
//! On the session bus the thread also follows whether a screen reader is on (Linux only,
//! `a11y_status`): `org.a11y.Status`'s `IsEnabled`, read at start and followed by its
//! `PropertiesChanged`. The slot keeps the last word and wakes the UI thread when it changes,
//! and the host makes AccessKit's adapter only while it is true (`crate::accessibility`).
//!
//! Each value is decoded inside the boundary guard (`guard_callback`, `panic=dbus`): a panic
//! there loses that value only. The thread's body runs inside the same guard, and the payload is
//! dropped with `drop_panic_payload` (guideline 53). The lines are fixed words (rule 7), never a
//! value, a key or an error's text.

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
mod a11y_status;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod session;

/// The thread's name.
pub(crate) const THREAD_NAME: &str = "framebind-dbus";
/// The line of a start with no settings from the bus: no bus, no portal, no answer in time, or
/// no thread.
pub(crate) const DEFAULTS_LINE: &str = "settings=defaults";
/// The line of a value of the wrong type: once per key and thread.
pub(crate) const REFUSED_LINE: &str = "warning=DbusValueRefused";
/// The line of a close that did not see the thread end in time: the thread is left to end on its
/// own.
pub(crate) const CLOSE_LATE_LINE: &str = "dbus_error=CloseLate";
/// The entry name of the boundary guard's `panic=` line.
const GUARD_ENTRY: &str = "dbus";
/// How long the host's close waits for the thread to end. The thread's every wait races the
/// stop but the end of its connection, which is bounded within this wait
/// (`portal::END_BOUND_MS`); the bound keeps a fault in `zbus` from holding the UI thread.
#[cfg(target_os = "linux")]
const CLOSE_WAIT: Duration = Duration::from_millis(500);
/// How long the UI thread waits at start, before the first configure draws, for the first read
/// of the settings: long enough for the session bus's connection and one `ReadAll` on a running
/// portal, which started together with the font scan, so that the first frame is in the user's
/// colours; short enough that a slow portal (one the bus starts on this read) delays the first
/// frame by no more than a frame or two of a cold start would. A missing bus or portal ends the
/// wait at once.
#[cfg_attr(
    not(target_os = "linux"),
    expect(dead_code, reason = "the Linux start waits with it")
)]
pub(crate) const FIRST_SETTINGS_WAIT: Duration = Duration::from_millis(150);

/// Locks `mutex`, taking it back from a panic: only plain values sit under the module's locks,
/// and no code but this module's own runs under them.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the thread hands the UI thread: the latest settings and whether a wake is owed. The
/// thread holds a reference, so the slot, and with it a reference to the wake hook, can drop on
/// the D-Bus thread when that thread ends after the host's close; both are `Send + Sync`.
pub(crate) struct SettingsSlot {
    state: Mutex<SlotState>,
    /// Signalled when the first read is done.
    first_read: Condvar,
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct SlotState {
    settings: SystemSettings,
    /// A value came since the UI thread last took the slot.
    fresh: bool,
    /// The session was locked or unlocked since the UI thread last asked
    /// ([`SettingsSlot::take_session_lock`]): the last word on it.
    session_lock: Option<bool>,
    /// Whether the bus says that a screen reader is on (`a11y_status`): off until it says so.
    screen_reader: bool,
    /// The screen reader came on or went off since the UI thread last asked
    /// ([`SettingsSlot::take_screen_reader`]).
    screen_reader_moved: bool,
    /// The wake hook was called since the UI thread last took the slot.
    wake_owed: bool,
    /// The thread's first read is done, or there is none to wait for.
    first_read_done: bool,
    closed: bool,
}

impl SettingsSlot {
    /// An open slot at the defaults whose first value calls `wake`.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Arc<SettingsSlot> {
        Arc::new(SettingsSlot {
            state: Mutex::new(SlotState::default()),
            first_read: Condvar::new(),
            wake,
        })
    }

    /// Makes `change`, and calls the wake hook when none is owed. A value the settings already
    /// hold, and any value after the close, does nothing. Any thread; no heap operation.
    fn send(&self, change: settings::Change) {
        let wake = {
            let mut state = lock(&self.state);
            if state.closed {
                return;
            }
            let before = state.settings;
            state.settings.take(change);
            if state.settings == before {
                return;
            }
            state.fresh = true;
            !std::mem::replace(&mut state.wake_owed, true)
        };
        if wake {
            (self.wake)();
        }
    }

    /// The session was locked or unlocked: calls the wake hook when none is owed. A repeated lock
    /// counts, as the user may have ended the last one for the app; nothing after the close. Any
    /// thread; no heap operation.
    fn send_session_lock(&self, locked: bool) {
        let wake = {
            let mut state = lock(&self.state);
            if state.closed {
                return;
            }
            state.session_lock = Some(locked);
            !std::mem::replace(&mut state.wake_owed, true)
        };
        if wake {
            (self.wake)();
        }
    }

    /// The bus says that a screen reader is `on` or not: calls the wake hook when none is owed. A
    /// word the slot already holds, and any word after the close, does nothing, so a peer that
    /// repeats itself wakes nothing. Any thread; no heap operation.
    fn send_screen_reader(&self, on: bool) {
        let wake = {
            let mut state = lock(&self.state);
            if state.closed || state.screen_reader == on {
                return;
            }
            state.screen_reader = on;
            state.screen_reader_moved = true;
            !std::mem::replace(&mut state.wake_owed, true)
        };
        if wake {
            (self.wake)();
        }
    }

    /// Whether a screen reader is on, when that changed since the last call. The UI thread, after
    /// [`SettingsSlot::take`] at the same wake.
    pub(crate) fn take_screen_reader(&self) -> Option<bool> {
        let mut state = lock(&self.state);
        std::mem::take(&mut state.screen_reader_moved).then_some(state.screen_reader)
    }

    /// Whether the session was locked or unlocked since the last call, the last word on it. The UI
    /// thread, after [`SettingsSlot::take`] at the same wake, which clears the wake owed.
    pub(crate) fn take_session_lock(&self) -> Option<bool> {
        lock(&self.state).session_lock.take()
    }

    /// The settings when a value came since the last take. The UI thread; no heap operation.
    pub(crate) fn take(&self) -> Option<SystemSettings> {
        let mut state = lock(&self.state);
        state.wake_owed = false;
        std::mem::take(&mut state.fresh).then_some(state.settings)
    }

    /// Writes the settings that came since the last take into the app through `driver`; true
    /// when one changed. The shell takes the slot itself (`WindowState::settings_arrived`), so
    /// the button layout reaches its frame too.
    #[cfg(test)]
    pub(crate) fn apply<W: SurfaceWindow, I: ShellInput>(&self, driver: &mut Driver<W, I>) -> bool {
        self.take().is_some_and(|settings| settings.apply(driver))
    }

    /// The first read is done, or there is none: a wait for it ends. Any thread.
    fn first_read_done(&self) {
        lock(&self.state).first_read_done = true;
        self.first_read.notify_all();
    }

    /// Waits at most `bound` for the first read; true when it is done. The UI thread, once at
    /// start ([`FIRST_SETTINGS_WAIT`]).
    pub(crate) fn wait_first_read(&self, bound: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .first_read
            .wait_timeout_while(state, bound, |state| !state.first_read_done)
            .unwrap_or_else(PoisonError::into_inner);
        state.first_read_done
    }

    /// Closes the slot: a value after it reaches nothing, and no wait waits for it.
    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        state.first_read_done = true;
        drop(state);
        self.first_read.notify_all();
    }
}

/// The host's close, as the thread sees it: a flag, a waker for the executor that waits on it,
/// and a condition for a plain thread.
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
    /// Fires the stop and wakes what waits on it. The waker runs after the lock is let go.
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

    /// Blocks the calling thread until the stop fires.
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

/// What the thread's body reports to: each value it reads or is told, and a start with nothing.
pub(crate) struct Client {
    slot: Arc<SettingsSlot>,
    errors: Log,
    defaults_logged: AtomicBool,
    /// The keys whose refused value was logged, one bit each (`settings::key_bit`).
    refused_keys: AtomicU16,
    /// The screen reader's refused value was logged.
    screen_reader_refused: AtomicBool,
    session_locks: Mutex<SessionLocks>,
}

impl Client {
    fn new(slot: Arc<SettingsSlot>, errors: Log) -> Client {
        Client {
            slot,
            errors,
            defaults_logged: AtomicBool::new(false),
            refused_keys: AtomicU16::new(0),
            screen_reader_refused: AtomicBool::new(false),
            session_locks: Mutex::new(SessionLocks::default()),
        }
    }

    /// One value from the bus: decoded inside the boundary guard and handed to the slot. A value
    /// of the wrong type logs [`REFUSED_LINE`] the first time for its key, so a peer that sends
    /// bad values again and again grows no log; an unknown key is ignored.
    pub(crate) fn value(&self, namespace: &str, key: &str, value: &PortalValue) {
        self.guarded(|| match decode(namespace, key, value) {
            Decoded::Change(change) => self.slot.send(change),
            Decoded::Unknown => {}
            Decoded::Refused => self.refused(namespace, key),
        });
    }

    /// `org.a11y.Status`'s `IsEnabled`, as the bus gave it: a boolean, in at most one variant,
    /// reaches the slot; any other value is refused, [`REFUSED_LINE`] the first time only, and
    /// changes nothing. The bus code calls it inside [`Client::guarded`].
    pub(crate) fn screen_reader(&self, value: &PortalValue) {
        match screen_reader_value(value) {
            Some(on) => self.slot.send_screen_reader(on),
            None => {
                if !self.screen_reader_refused.swap(true, Ordering::AcqRel) {
                    (self.errors)(REFUSED_LINE);
                }
            }
        }
    }

    /// `source` says that the session is `locked` or not. The bus code calls it inside
    /// [`Client::guarded`].
    pub(crate) fn session_locked(&self, source: LockSource, locked: bool) {
        let told = lock(&self.session_locks).says(source, locked);
        if let Some(locked) = told {
            self.slot.send_session_lock(locked);
        }
    }

    /// Logs [`REFUSED_LINE`] for a key the first time only.
    fn refused(&self, namespace: &str, key: &str) {
        // `decode` refuses only the keys the host reads, and each has a bit.
        let Some(bit) = settings::key_bit(namespace, key).map(|bit| 1u16 << bit) else {
            return;
        };
        if self.refused_keys.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            (self.errors)(REFUSED_LINE);
        }
    }

    /// The first read is done: the UI thread's wait for it ends.
    pub(crate) fn first_read_done(&self) {
        self.slot.first_read_done();
    }

    /// The bus or the portal is not there, or did not answer in time: [`DEFAULTS_LINE`], once,
    /// and the UI thread's wait for the first read ends.
    pub(crate) fn unavailable(&self) {
        if !self.defaults_logged.swap(true, Ordering::AcqRel) {
            (self.errors)(DEFAULTS_LINE);
        }
        self.first_read_done();
    }

    /// Runs `body` inside the boundary guard: a panic is one `panic=dbus` line, and is not
    /// carried further.
    pub(crate) fn guarded(&self, body: impl FnOnce()) {
        guard_callback(&*self.errors, GUARD_ENTRY, (), body);
    }
}

/// The boolean of `IsEnabled`'s value, in at most one variant (a `Get` answer's `v`, as
/// `portal::portal_value` keeps it); `None` for any other value.
fn screen_reader_value(value: &PortalValue) -> Option<bool> {
    match value {
        PortalValue::Bool(on) => Some(*on),
        PortalValue::Variant(inner) => match **inner {
            PortalValue::Bool(on) => Some(on),
            _ => None,
        },
        _ => None,
    }
}

/// The `framebind-dbus` thread: one per host, ended by the host's close and by its drop.
pub(crate) struct DbusThread {
    slot: Arc<SettingsSlot>,
    stop: Arc<Stop>,
    ended: std::sync::mpsc::Receiver<()>,
    handle: Option<JoinHandle<()>>,
    errors: Log,
    /// How long the close waits for the thread's end: `CLOSE_WAIT` for the host's thread.
    close_wait: Duration,
}

impl DbusThread {
    /// Starts the thread on `body`, which reports to a [`Client`] over `slot` and returns once
    /// the [`Stop`] fires; the close waits at most `close_wait` for its end. A thread the system
    /// refuses logs [`DEFAULTS_LINE`]: the app keeps the defaults.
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
                // Sent when the body returns or unwinds out of the guard's reach.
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

    /// The host's close: the slot first, so nothing more reaches the app, then the stop, then a
    /// wait of at most its close wait for the thread's end. A thread that has not ended by then
    /// is left to end on its own, after [`CLOSE_LATE_LINE`]. A second call does nothing.
    pub(crate) fn close(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        self.slot.close();
        self.stop.fire();
        match self.ended.recv_timeout(self.close_wait) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                // The thread has left its body; the join only collects it.
                let _ = handle.join();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (self.errors)(CLOSE_LATE_LINE),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
impl DbusThread {
    /// Whether the thread left its body on its own within `bound`, a hang guard; the close then
    /// only collects it.
    fn ended_within(&self, bound: Duration) -> bool {
        matches!(
            self.ended.recv_timeout(bound),
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        )
    }
}

impl Drop for DbusThread {
    fn drop(&mut self) {
        self.close();
    }
}

/// Tells the close that the thread left its body, on a return and on an unwind alike, and ends
/// the UI thread's wait for a first read that now never comes.
struct Ended(std::sync::mpsc::SyncSender<()>, Arc<SettingsSlot>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.1.first_read_done();
        // One word in a channel of one never waits; a close that stopped waiting reads none.
        let _ = self.0.try_send(());
    }
}

/// Starts the host's D-Bus thread on the session bus's settings portal; its values reach `slot`.
#[cfg(target_os = "linux")]
pub(crate) fn start(slot: Arc<SettingsSlot>, errors: Log) -> DbusThread {
    DbusThread::spawn(slot, errors, CLOSE_WAIT, portal::serve)
}

#[cfg(test)]
mod tests;
