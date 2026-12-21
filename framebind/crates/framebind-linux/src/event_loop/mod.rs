//! The Linux event loop's descriptors (desktop spec §5.4, D-DESKTOP-06): one `poll` on
//! `rustix` over the display's descriptor, the wake `eventfd`, one deadline `timerfd`, one for
//! the repeat of a held key and one for the clear of a sensitive clip, on `CLOCK_BOOTTIME`. No
//! periodic timer: at rest the loop sleeps in `poll` until the compositor, the wake hook or a
//! timer has something. The clipboard's transfers have threads of their own
//! (`wayland::clipboard`), which wake the loop when a paste's read ends.
//!
//! The timer's setting for each [`NextWake`] is a pure step ([`TimerSetting::of`]), tested on
//! any machine; the descriptors themselves are Linux-only.

use std::io::ErrorKind;

use framebind_host::vsync_arm::NextWake;

#[cfg(target_os = "linux")]
pub(crate) use descriptors::{Descriptors, boot_ms, boot_ns, now_ns};

const NS_PER_MS: i64 = 1_000_000;
const MS_PER_S: u32 = 1_000;
const NS_PER_S: i64 = 1_000_000_000;

/// What a flush or a read of the display's socket did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SocketStep {
    /// It went through.
    Done,
    /// The socket had no room or nothing to read. After a flush, requests still wait to be
    /// sent, so the loop also waits for the display to be writable.
    WouldBlock,
    /// The connection is lost.
    Failed,
}

impl SocketStep {
    /// The step of `result`, whose error is `None` when it is no I/O error (a protocol error).
    pub(crate) fn of(result: Result<(), Option<ErrorKind>>) -> SocketStep {
        match result {
            Ok(()) => SocketStep::Done,
            Err(Some(ErrorKind::WouldBlock)) => SocketStep::WouldBlock,
            Err(_) => SocketStep::Failed,
        }
    }
}

/// What the deadline timer, or the one of a held key, does after a call into the driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerSetting {
    /// It stays as it is.
    Keep,
    /// It is cancelled.
    Cancel,
    /// It fires once after `secs` and `nanos`, which are never both 0: a zero `timerfd` value
    /// disarms it.
    Fire {
        /// Whole seconds.
        secs: i64,
        /// Nanoseconds within the second.
        nanos: i64,
    },
}

impl TimerSetting {
    /// It fires once `delay_ns` from now, and at once for a delay of 0 or less.
    pub(crate) const fn after_ns(delay_ns: i64) -> TimerSetting {
        let delay_ns = if delay_ns < 1 { 1 } else { delay_ns };
        TimerSetting::Fire {
            secs: delay_ns / NS_PER_S,
            nanos: delay_ns % NS_PER_S,
        }
    }

    /// The timer for `next`: a tick asked for or nothing wanted cancels it, and a deadline sets
    /// it, a deadline already passed to 1 ns so it fires at once.
    pub(crate) fn of(next: NextWake) -> TimerSetting {
        match next {
            NextWake::Unchanged => TimerSetting::Keep,
            NextWake::Vsync | NextWake::Nothing => TimerSetting::Cancel,
            NextWake::Deadline { delay_ms: 0 } => TimerSetting::Fire { secs: 0, nanos: 1 },
            NextWake::Deadline { delay_ms } => TimerSetting::Fire {
                secs: i64::from(delay_ms / MS_PER_S),
                nanos: i64::from(delay_ms % MS_PER_S) * NS_PER_MS,
            },
        }
    }
}

/// What the deadline timer was last told, so it is not cancelled again and again: a hover wants
/// no timer, and a mouse sends a thousand of them a second.
#[derive(Default)]
pub(crate) struct DeadlineTimer {
    /// It was set and has not fired or been cancelled.
    set: bool,
}

impl DeadlineTimer {
    /// The timer for `next`, as [`TimerSetting::of`]: a cancel of a timer that is not set keeps
    /// it.
    pub(crate) fn follow(&mut self, next: NextWake) -> TimerSetting {
        let setting = TimerSetting::of(next);
        match setting {
            TimerSetting::Keep => {}
            TimerSetting::Cancel if !self.set => return TimerSetting::Keep,
            TimerSetting::Cancel => self.set = false,
            TimerSetting::Fire { .. } => self.set = true,
        }
        setting
    }

    /// It fired.
    pub(crate) fn fired(&mut self) {
        self.set = false;
    }
}

#[cfg(target_os = "linux")]
mod descriptors;

#[cfg(test)]
mod tests;
