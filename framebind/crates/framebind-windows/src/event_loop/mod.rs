//! The event loop: one `MsgWaitForMultipleObjectsEx` without a timeout, over the wake event, the
//! deadline timer, a memory notification and the thread's messages.
//!
//! While the user drags the window's frame or has its menu open, Windows runs a loop of its own
//! inside `DefWindowProcW`. Messages still reach the window, so it draws and resizes. The wake and
//! the deadline wait until that loop ends.

use framebind_host::vsync_arm::NextWake;

#[cfg(target_os = "windows")]
pub(crate) mod run;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the Win32 calls of the loop's handles, messages and clock"
)]
pub(crate) mod waits;

/// A waitable timer counts in units of 100 ns.
const UNITS_PER_MS: i64 = 10_000;

/// The positions in the wait. It answers with the position of what ended it (`WAIT_OBJECT_0` is 0).
const WAKE_AT: u32 = 0;
const TIMER_AT: u32 = 1;
const MEMORY_AT: u32 = 2;
const MESSAGES_AT: u32 = 3;

/// The memory notification to watch. Each one stays set while its state lasts, so watching the low
/// one after it fired would keep the loop spinning. The high one is watched until memory is
/// plentiful again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MemoryWatch {
    #[default]
    Low,
    High,
}

impl MemoryWatch {
    /// The notification to watch next, and whether to tell the app that memory runs low.
    pub(crate) const fn fired(self) -> (MemoryWatch, bool) {
        match self {
            MemoryWatch::Low => (MemoryWatch::High, true),
            MemoryWatch::High => (MemoryWatch::Low, false),
        }
    }
}

/// What to do with the deadline timer after a call into the window's client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerSetting {
    Keep,
    Cancel,
    /// Fires once. The time is negative, since `SetWaitableTimer` takes a positive one as a date.
    Fire {
        /// Below 0.
        due_100ns: i64,
    },
}

impl TimerSetting {
    /// A deadline that has passed gets the shortest wait.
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
    Wake,
    Timer,
    Memory,
    Messages,
    /// The wait itself failed.
    Failed,
}

impl Woken {
    /// The wait has no timeout, so any other answer is a failure.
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

/// What the loop does before it runs the messages. It runs those after every wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ready {
    pub(crate) wake: bool,
    pub(crate) timer: bool,
    /// Set by the waits, never by [`Ready::of`].
    pub(crate) low_memory: bool,
}

impl Ready {
    /// `None` after a failed wait. A wait reports only the first handle that is set, so after a
    /// wake the timer is checked too. An app that wakes itself on every delivery would otherwise
    /// never reach its deadline.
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
