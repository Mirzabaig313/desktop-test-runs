//! The frame source of a window (desktop spec §6.6): a thread, `framebind-vsync`, that waits for
//! the compositor's next tick when the window asks for one, and then tells the window.
//!
//! One ask is one tick ([`VsyncArm`](framebind_host::vsync_arm::VsyncArm) asks for the next one
//! only when a frame is wanted). Unasked, the thread sleeps on a condition variable: at rest it
//! makes no wait and no tick. Every ask gets its tick, also when the compositor's wait fails (the
//! display is off): the thread then sleeps about a frame instead, so the window never waits for a
//! tick that does not come. It sleeps too when the compositor does not pace: after a tick less
//! than [`MIN_TICK_GAP_NS`] behind the one before, and after each wait shorter than
//! [`MIN_WAIT_NS`] from the [`MAX_SHORT_WAITS`]th in a row on, since a wait that returns at once
//! while every frame takes a few ms keeps the ticks apart and paces nothing.
//!
//! The thread tells the window with a nudge, a message that carries nothing, and leaves what
//! happened in a record both share ([`Shared::news`]), which a message from another process
//! cannot change.
//!
//! **Bound and end.** One thread for each window. [`VsyncSource::end_within`] and the source's
//! drop end it: it looks after every wait, and a wait of the compositor's is short. The UI thread
//! waits for that, at most [`MAX_END_WAIT_MS`]; a thread still in a wait then ends by itself after
//! it, and tells nobody. A panic in the thread ends it too and is news
//! ([`VsyncNews::Ended`]): without it an animation would stop for good.
//!
//! The clock is behind [`CompositorClock`], so the thread runs in the tests of any machine.

use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the compositor's clock, looked up at run time")]
pub(crate) mod clock;

/// The thread's name.
const THREAD_NAME: &str = "framebind-vsync";

/// The entry name of a panic in the thread: `panic=vsync`.
const VSYNC_ENTRY: &str = "vsync";

/// How long the UI thread waits for the thread's end, in ms.
const MAX_END_WAIT_MS: u64 = 1_000;

/// The longest one wait for the compositor's clock, in ms: a wait that gets no tick in this time
/// is paced by `PAUSE_MS` instead.
#[cfg(target_os = "windows")]
const MAX_CLOCK_WAIT_MS: u32 = 100;

/// The sleep in place of a tick the compositor did not give, in ms: about a frame at 60 Hz.
#[cfg(target_os = "windows")]
const PAUSE_MS: u64 = 16;

/// Two ticks closer than this, in ns, were not paced by a compositor: no display is faster than
/// 1,000 Hz.
const MIN_TICK_GAP_NS: i64 = 1_000_000;

/// A wait of the compositor's clock shorter than this, in ns, may not have waited at all.
const MIN_WAIT_NS: i64 = 1_000_000;

/// After this many waits in a row shorter than [`MIN_WAIT_NS`], each further one is paced: a wait
/// that starts just before a tick is short and right, while many in a row say that the clock does
/// not wait (the display is off).
const MAX_SHORT_WAITS: u32 = 8;

/// What a wait for the compositor's next tick came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waited {
    /// The tick came.
    Ticked,
    /// None did: the display is off, the wait took too long or it failed.
    Failed,
}

/// The compositor's clock, as the thread uses it.
pub(crate) trait CompositorClock: Send + 'static {
    /// Waits for the next tick, for a bounded time.
    fn wait(&mut self) -> Waited;
    /// The frame clock.
    fn now_ns(&self) -> i64;
    /// Sleeps about a frame.
    fn pause(&mut self);
}

/// How the thread waits for the compositor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitKind {
    /// `DCompositionWaitForCompositorClock`, which Windows 11 (build 22000) brought.
    CompositorClock,
    /// `DwmFlush`, on an older Windows: coarser.
    DwmFlush,
}

impl WaitKind {
    /// The wait for a Windows that has the compositor's clock, or has not.
    pub(crate) fn of(has_clock: bool) -> WaitKind {
        if has_clock {
            WaitKind::CompositorClock
        } else {
            WaitKind::DwmFlush
        }
    }

    /// The line that says what this Windows lacks.
    pub(crate) fn limit_line(self) -> Option<&'static str> {
        match self {
            WaitKind::CompositorClock => None,
            WaitKind::DwmFlush => Some("limit=vsync_dwmflush"),
        }
    }
}

/// Reads the answer of `DCompositionWaitForCompositorClock` with no handle beside the clock: 0
/// (`WAIT_OBJECT_0`) is a tick.
pub(crate) fn compositor_waited(answer: u32) -> Waited {
    if answer == 0 {
        Waited::Ticked
    } else {
        Waited::Failed
    }
}

/// What the thread has to say to its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VsyncNews {
    /// Nothing: the message was not the thread's, or its news was taken.
    Nothing,
    /// The tick asked for.
    Tick,
    /// The thread ended on its own, after a panic: no tick comes any more.
    Ended,
}

#[derive(Debug, Default)]
struct Record {
    /// A tick is asked for and the thread has not begun to wait for it.
    asked: bool,
    /// The tick came and the window has not taken it.
    ticked: bool,
    /// The thread panicked and the window has not heard.
    broken: bool,
    /// The window wants no more ticks.
    ending: bool,
    /// The thread is past its last call of the clock and the nudge.
    ended: bool,
}

/// What the thread and its window share.
#[derive(Debug, Default)]
struct Shared {
    record: Mutex<Record>,
    changed: Condvar,
}

impl Shared {
    /// No code of a caller's runs under this lock, so a panic elsewhere leaves the record whole.
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self) {
        self.lock().asked = true;
        self.changed.notify_all();
    }

    fn news(&self) -> VsyncNews {
        let mut record = self.lock();
        if std::mem::take(&mut record.broken) {
            VsyncNews::Ended
        } else if std::mem::take(&mut record.ticked) {
            VsyncNews::Tick
        } else {
            VsyncNews::Nothing
        }
    }

    /// Sleeps until a tick is asked for, and takes the ask; false once the source ends.
    fn wait_for_ask(&self) -> bool {
        let idle = |record: &mut Record| !record.asked && !record.ending;
        let mut record = self
            .changed
            .wait_while(self.lock(), idle)
            .unwrap_or_else(PoisonError::into_inner);
        record.asked = false;
        !record.ending
    }

    /// Changes the record, unless the source ends; false then.
    fn tell(&self, change: impl FnOnce(&mut Record)) -> bool {
        let mut record = self.lock();
        if record.ending {
            return false;
        }
        change(&mut record);
        true
    }
}

/// Says that the thread ended, however it does.
struct EndOnDrop<'a>(&'a Shared);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.lock().ended = true;
        self.0.changed.notify_all();
    }
}

/// The thread's own side: the clock, the nudge, the time of the last tick and the short waits.
struct Ticker<C, N> {
    clock: C,
    /// Tells the window to look at the news; false when the message could not be sent.
    nudge: N,
    last_tick_ns: Option<i64>,
    /// The waits in a row shorter than [`MIN_WAIT_NS`].
    short_waits: u32,
}

impl<C: CompositorClock, N: FnMut() -> bool> Ticker<C, N> {
    /// One ask and its tick; false once the source ends. No heap operation.
    fn turn(&mut self, shared: &Shared) -> bool {
        if !shared.wait_for_ask() {
            return false;
        }
        let started_ns = self.clock.now_ns();
        let waited = self.clock.wait();
        let now_ns = self.clock.now_ns();
        self.short_waits = if now_ns.saturating_sub(started_ns) < MIN_WAIT_NS {
            self.short_waits.saturating_add(1)
        } else {
            0
        };
        let at_once = |last_ns: i64| now_ns.saturating_sub(last_ns) < MIN_TICK_GAP_NS;
        let unpaced = self.short_waits >= MAX_SHORT_WAITS || self.last_tick_ns.is_some_and(at_once);
        if waited == Waited::Failed || unpaced {
            self.clock.pause();
        }
        self.last_tick_ns = Some(self.clock.now_ns());
        shared.tell(|record| record.ticked = true) && self.send_nudge(shared)
    }

    /// Nudges the window until it goes through: a message is refused while the window's queue is
    /// full, and a tick lost then would be the last. False once the source ends.
    fn send_nudge(&mut self, shared: &Shared) -> bool {
        while !(self.nudge)() {
            self.clock.pause();
            if shared.lock().ending {
                return false;
            }
        }
        true
    }
}

/// The vsync thread of one window (module docs).
#[derive(Debug)]
pub(crate) struct VsyncSource {
    shared: Arc<Shared>,
}

impl VsyncSource {
    /// Starts the thread, with no tick asked for. `nudge` tells the window that there is news,
    /// and says whether the message went out; it runs on the thread, as `clock` does. A panic's
    /// line goes to `errors`.
    ///
    /// # Errors
    /// The system's, when it has no thread left.
    pub(crate) fn start<C: CompositorClock>(
        clock: C,
        errors: Log,
        nudge: impl FnMut() -> bool + Send + 'static,
    ) -> io::Result<VsyncSource> {
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        let body = move || {
            let shared = &*thread_shared;
            let _end = EndOnDrop(shared);
            let mut ticker = Ticker {
                clock,
                nudge,
                last_tick_ns: None,
                short_waits: 0,
            };
            let finished = guard_callback(&*errors, VSYNC_ENTRY, false, || {
                while ticker.turn(shared) {}
                true
            });
            if !finished && shared.tell(|record| record.broken = true) {
                guard_callback(&*errors, VSYNC_ENTRY, false, || ticker.send_nudge(shared));
            }
        };
        // The handle is dropped: `Record::ended` says when the thread is done.
        std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(body)?;
        Ok(VsyncSource { shared })
    }

    /// Asks for one tick. Never waits for the compositor, and no heap operation.
    pub(crate) fn ask(&self) {
        self.shared.ask();
    }

    /// What the thread has to say, taken: each tick is read once.
    pub(crate) fn news(&self) -> VsyncNews {
        self.shared.news()
    }

    /// Ends the thread and waits until it did, for at most `limit`; false when it is still in a
    /// wait of the compositor's then. From here on it tells nothing.
    pub(crate) fn end_within(&self, limit: Duration) -> bool {
        let mut record = self.shared.lock();
        record.ending = true;
        record.ticked = false;
        self.shared.changed.notify_all();
        let running = |record: &mut Record| !record.ended;
        let (record, _) = self
            .shared
            .changed
            .wait_timeout_while(record, limit, running)
            .unwrap_or_else(PoisonError::into_inner);
        record.ended
    }
}

impl Drop for VsyncSource {
    fn drop(&mut self) {
        self.end_within(Duration::from_millis(MAX_END_WAIT_MS));
    }
}

#[cfg(test)]
mod tests;
