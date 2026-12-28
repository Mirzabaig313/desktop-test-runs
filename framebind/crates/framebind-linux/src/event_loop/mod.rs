//! The event loop's descriptors: one `poll` over the display, a wake `eventfd` and one-shot timers.
//! No timer is periodic, so the loop sleeps until there is something to do.

use std::io::ErrorKind;

use framebind_host::vsync_arm::NextWake;

#[cfg(target_os = "linux")]
pub(crate) use descriptors::{Descriptors, boot_ms, boot_ns, now_ns};

const NS_PER_MS: i64 = 1_000_000;
const MS_PER_S: u32 = 1_000;
const NS_PER_S: i64 = 1_000_000_000;

/// The result of a flush or a read on the display's socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SocketStep {
    Done,
    /// The socket was full or had nothing to read. After a full flush the loop also waits for room.
    WouldBlock,
    /// The connection is lost.
    Failed,
}

impl SocketStep {
    /// The error is `None` for a protocol error.
    pub(crate) fn of(result: Result<(), Option<ErrorKind>>) -> SocketStep {
        match result {
            Ok(()) => SocketStep::Done,
            Err(Some(ErrorKind::WouldBlock)) => SocketStep::WouldBlock,
            Err(_) => SocketStep::Failed,
        }
    }
}

/// What to do with a timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerSetting {
    Keep,
    Cancel,
    /// Fires once after `secs` and `nanos`. They are never both 0, which would disarm a `timerfd`.
    Fire {
        secs: i64,
        nanos: i64,
    },
}

impl TimerSetting {
    /// Fires once `delay_ns` from now. A delay of 0 or less fires at once.
    pub(crate) const fn after_ns(delay_ns: i64) -> TimerSetting {
        let delay_ns = if delay_ns < 1 { 1 } else { delay_ns };
        TimerSetting::Fire {
            secs: delay_ns / NS_PER_S,
            nanos: delay_ns % NS_PER_S,
        }
    }

    /// The deadline timer's setting for `next`. A frame that was asked for replaces the timer.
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

/// Avoids cancelling a timer that is not set. A mouse can move a thousand times a second, and each
/// move would otherwise cost a system call.
#[derive(Default)]
pub(crate) struct DeadlineTimer {
    set: bool,
}

impl DeadlineTimer {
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

    pub(crate) fn fired(&mut self) {
        self.set = false;
    }
}

#[cfg(target_os = "linux")]
mod descriptors;

#[cfg(test)]
mod tests;
