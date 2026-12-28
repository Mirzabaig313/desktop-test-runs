//! A thread that waits for the compositor's next tick when the window asks for one, and then tells
//! the window.
//!
//! Every ask gets a tick, and without one the thread sleeps. If the wait fails or returns at once,
//! as it can while the display is off, the thread sleeps about a frame instead, so an animation
//! neither stops nor spins.
//!
//! The thread posts the window an empty message. What happened is in a record that both share,
//! since any process can post that message.
//!
//! The window ends the thread and waits for it, but not longer than [`MAX_END_WAIT_MS`].

use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the compositor's clock, looked up at run time")]
pub(crate) mod clock;

const THREAD_NAME: &str = "framebind-vsync";

const VSYNC_ENTRY: &str = "vsync";

/// How long the UI thread waits for this thread to end.
const MAX_END_WAIT_MS: u64 = 1_000;

/// The longest wait for one tick.
#[cfg(target_os = "windows")]
const MAX_CLOCK_WAIT_MS: u32 = 100;

/// Used in place of a missing tick: about a frame at 60 Hz.
#[cfg(target_os = "windows")]
const PAUSE_MS: u64 = 16;

/// Ticks closer together than 1 ms did not come from a display.
const MIN_TICK_GAP_NS: i64 = 1_000_000;

/// A shorter wait may not have waited at all.
const MIN_WAIT_NS: i64 = 1_000_000;

/// One short wait is normal, just before a tick. This many in a row mean that the clock does not
/// wait.
const MAX_SHORT_WAITS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waited {
    Ticked,
    /// The display is off, the wait took too long, or it failed.
    Failed,
}

pub(crate) trait CompositorClock: Send + 'static {
    /// Waits for the next tick, for a limited time.
    fn wait(&mut self) -> Waited;
    /// The frame clock.
    fn now_ns(&self) -> i64;
    /// Sleeps for about a frame.
    fn pause(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitKind {
    /// `DCompositionWaitForCompositorClock`, on Windows 11 and later.
    CompositorClock,
    /// `DwmFlush`, which is coarser.
    DwmFlush,
}

impl WaitKind {
    pub(crate) fn of(has_clock: bool) -> WaitKind {
        if has_clock {
            WaitKind::CompositorClock
        } else {
            WaitKind::DwmFlush
        }
    }

    /// Logged when Windows has no compositor clock.
    pub(crate) fn limit_line(self) -> Option<&'static str> {
        match self {
            WaitKind::CompositorClock => None,
            WaitKind::DwmFlush => Some("limit=vsync_dwmflush"),
        }
    }
}

/// `answer` is from `DCompositionWaitForCompositorClock` without handles, so 0 (`WAIT_OBJECT_0`) is
/// a tick.
pub(crate) fn compositor_waited(answer: u32) -> Waited {
    if answer == 0 {
        Waited::Ticked
    } else {
        Waited::Failed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VsyncNews {
    /// The message was not the thread's, or its news was already taken.
    Nothing,
    Tick,
    /// The thread panicked, so no tick comes any more.
    Ended,
}

#[derive(Debug, Default)]
struct Record {
    /// The thread has not begun to wait for the tick.
    asked: bool,
    /// The window has not taken the tick.
    ticked: bool,
    /// The thread panicked, and the window does not know yet.
    broken: bool,
    /// The window wants no more ticks.
    ending: bool,
    /// The thread makes no more calls to the clock or the nudge.
    ended: bool,
}

#[derive(Debug, Default)]
struct Shared {
    record: Mutex<Record>,
    changed: Condvar,
}

impl Shared {
    /// No outside code runs under this lock, so the record is whole even after a panic.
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

    /// Sleeps until a tick is asked for. False once the source ends.
    fn wait_for_ask(&self) -> bool {
        let idle = |record: &mut Record| !record.asked && !record.ending;
        let mut record = self
            .changed
            .wait_while(self.lock(), idle)
            .unwrap_or_else(PoisonError::into_inner);
        record.asked = false;
        !record.ending
    }

    /// Changes the record. False once the source ends.
    fn tell(&self, change: impl FnOnce(&mut Record)) -> bool {
        let mut record = self.lock();
        if record.ending {
            return false;
        }
        change(&mut record);
        true
    }
}

/// Marks the thread as ended, also after a panic.
struct EndOnDrop<'a>(&'a Shared);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.lock().ended = true;
        self.0.changed.notify_all();
    }
}

struct Ticker<C, N> {
    clock: C,
    /// Posts the message to the window. False when it could not be sent.
    nudge: N,
    last_tick_ns: Option<i64>,
    /// In a row, each shorter than [`MIN_WAIT_NS`].
    short_waits: u32,
}

impl<C: CompositorClock, N: FnMut() -> bool> Ticker<C, N> {
    /// Waits for an ask and answers it with a tick. False once the source ends.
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

    /// Tries until the message is sent. A full message queue refuses it, and a lost tick would be
    /// the last one. False once the source ends.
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

/// The vsync thread of one window.
#[derive(Debug)]
pub(crate) struct VsyncSource {
    shared: Arc<Shared>,
}

impl VsyncSource {
    /// Starts the thread. `nudge` runs on it, tells the window that there is news, and returns
    /// whether the message was sent.
    ///
    /// # Errors
    /// The system's error when it cannot start a thread.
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
        // `Record::ended` says when the thread is done, so its handle is not needed.
        std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(body)?;
        Ok(VsyncSource { shared })
    }

    /// Asks for one tick.
    pub(crate) fn ask(&self) {
        self.shared.ask();
    }

    /// Takes the news.
    pub(crate) fn news(&self) -> VsyncNews {
        self.shared.news()
    }

    /// Ends the thread. False when it is still in a wait after `limit`. It tells the window nothing
    /// from here on.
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
