//! The event loop's waits (desktop spec §5.4): one `MsgWaitForMultipleObjectsEx` over the wake
//! event, the deadline timer, a memory notification ([`MemoryWatch`]) and the thread's messages,
//! with no timeout. No thread and no periodic
//! timer: at rest the loop sleeps in that call until Windows, the wake hook or the deadline has
//! something.
//!
//! What a wait's answer and the app's next wake mean are pure steps ([`Woken`], [`Ready`],
//! [`TimerSetting`]), tested on any machine. The handles (`waits`) and the loop (`run`) are
//! Windows' own.
//!
//! **While the user drags the window's frame or has its menu open, Windows runs a loop of its
//! own** inside `DefWindowProcW`, and this one waits for it to return. Messages still reach the
//! window, the vsync thread's ticks among them, so it draws and resizes. The wake and the deadline
//! wait until the user lets go: neither is lost.

use framebind_host::vsync_arm::NextWake;

#[cfg(target_os = "windows")]
pub(crate) mod run;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the Win32 calls of the loop's handles, messages and clock"
)]
pub(crate) mod waits;

/// How many of a waitable timer's units of 100 ns are in 1 ms.
const UNITS_PER_MS: i64 = 10_000;

/// The places of the three handles in the wait, and of the messages after them: the wait answers
/// with the place of what ended it (`WAIT_OBJECT_0` is 0).
const WAKE_AT: u32 = 0;
const TIMER_AT: u32 = 1;
const MEMORY_AT: u32 = 2;
const MESSAGES_AT: u32 = 3;

/// Which of the two memory notifications the wait watches (HC §13, §17 item 15). Each stays set
/// while its state lasts, so the wait watches one at a time: the low one until it fires, which
/// tells the app once, then the high one until memory is plentiful again, which tells nothing.
/// Between the two thresholds neither is set, and the wait sleeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MemoryWatch {
    /// `LowMemoryResourceNotification`.
    #[default]
    Low,
    /// `HighMemoryResourceNotification`.
    High,
}

impl MemoryWatch {
    /// The watched notification fired: the one to watch next, and whether the app is told that
    /// memory runs low.
    pub(crate) const fn fired(self) -> (MemoryWatch, bool) {
        match self {
            MemoryWatch::Low => (MemoryWatch::High, true),
            MemoryWatch::High => (MemoryWatch::Low, false),
        }
    }
}

/// What the deadline timer does after a call into the window's client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerSetting {
    /// It stays as it is.
    Keep,
    /// It is cancelled.
    Cancel,
    /// It fires once, this many units of 100 ns from now, counted below 0: a due time of 0 or
    /// above is a date.
    Fire {
        /// Below 0.
        due_100ns: i64,
    },
}

impl TimerSetting {
    /// The timer for `next`: a tick asked for or nothing wanted cancels it, and a deadline sets
    /// it, a deadline already passed to the shortest wait, so it fires at once.
    pub(crate) fn of(next: NextWake) -> TimerSetting {
        match next {
            NextWake::Unchanged => TimerSetting::Keep,
            NextWake::Vsync | NextWake::Nothing => TimerSetting::Cancel,
            NextWake::Deadline { delay_ms } => TimerSetting::Fire {
                due_100ns: -(i64::from(delay_ms) * UNITS_PER_MS).max(1),
            },
        }
    }
}

/// What ended a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Woken {
    /// The wake event, which the wait reset.
    Wake,
    /// The deadline timer, which the wait reset.
    Timer,
    /// The memory notification the wait watches.
    Memory,
    /// Messages of the thread's.
    Messages,
    /// The wait itself failed: the loop has nothing left to sleep in.
    Failed,
}

impl Woken {
    /// Reads the answer of a wait over the three handles and the messages. The wait has no timeout,
    /// so an answer past them is a failure.
    pub(crate) fn of(answer: u32) -> Woken {
        match answer {
            WAKE_AT => Woken::Wake,
            TIMER_AT => Woken::Timer,
            MEMORY_AT => Woken::Memory,
            MESSAGES_AT => Woken::Messages,
            _ => Woken::Failed,
        }
    }
}

/// What the loop has to do before it runs the messages, which it does after every wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ready {
    pub(crate) wake: bool,
    pub(crate) timer: bool,
    /// Memory runs low: set by the waits from their [`MemoryWatch`], never by [`Ready::of`].
    pub(crate) low_memory: bool,
}

impl Ready {
    /// What `woken` leaves to do, or `None` after a failed wait. A wait names the first handle
    /// that is set and resets that one alone, so after a wake `take_timer` looks at the timer too:
    /// an app that wakes itself at every delivery would otherwise never reach its deadline.
    pub(crate) fn of(woken: Woken, take_timer: impl FnOnce() -> bool) -> Option<Ready> {
        match woken {
            Woken::Wake => Some(Ready {
                wake: true,
                timer: take_timer(),
                low_memory: false,
            }),
            Woken::Timer => Some(Ready {
                wake: false,
                timer: true,
                low_memory: false,
            }),
            Woken::Memory | Woken::Messages => Some(Ready::default()),
            Woken::Failed => None,
        }
    }
}

#[cfg(test)]
mod tests;
