//! The loop's descriptors on Linux: the wake `eventfd`, the deadline `timerfd`, the `timerfd` of
//! a held key, the clipboard's `timerfd`, the `poll` over them and the display's descriptor, the
//! frame clock and the clipboard's clock.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;

use rustix::event::{EventfdFlags, PollFd, PollFlags, eventfd, poll};
use rustix::io::{self, Errno};
use rustix::time::{
    ClockId, Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, clock_gettime,
    timerfd_create, timerfd_settime,
};

use framebind_host::vsync_arm::NextWake;

use super::TimerSetting;

/// The frame clock: `CLOCK_MONOTONIC` in ns, the clock of every time the driver takes.
pub(crate) fn now_ns() -> i64 {
    let now = clock_gettime(ClockId::Monotonic);
    now.tv_sec
        .saturating_mul(1_000_000_000)
        .saturating_add(now.tv_nsec)
}

/// The clipboard's clock: `CLOCK_BOOTTIME` in ns, which counts the time the machine is
/// suspended, so a sensitive clip's 60 s clear does not stretch over a suspend. Every time the
/// clipboard's policy takes and its timer are on it.
pub(crate) fn boot_ns() -> i64 {
    let now = clock_gettime(ClockId::Boottime);
    now.tv_sec
        .saturating_mul(1_000_000_000)
        .saturating_add(now.tv_nsec)
}

/// [`boot_ns`] in ms, the clock of the clipboard's transfers.
pub(crate) fn boot_ms() -> i64 {
    boot_ns() / 1_000_000
}

/// Which descriptors `poll` found readable. None is, when the wait ended because the display has
/// room for the requests that wait.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ready {
    pub(crate) display: bool,
    pub(crate) wake: bool,
    pub(crate) timer: bool,
    /// The held key's timer.
    pub(crate) repeat: bool,
    /// The clipboard's timer: a sensitive clip's clear.
    pub(crate) clip: bool,
    /// The check run's timer (`framebind_host::driver::check`), never set without one.
    pub(crate) check: bool,
}

/// The wake `eventfd`, the deadline `timerfd`, the held key's `timerfd`, the clipboard's
/// `timerfd` and, in a check run, the check's, each non-blocking and closed on exec.
///
/// A held key has a timer of its own because the deadline's is cancelled whenever a tick is
/// asked for, which each repeat that changes a field does.
pub(crate) struct Descriptors {
    /// Shared with the wake hook, which can outlive the loop on a sender's thread.
    wake: Arc<OwnedFd>,
    timer: OwnedFd,
    repeat: OwnedFd,
    /// On `CLOCK_BOOTTIME` ([`boot_ns`]), so it fires on time after a suspend.
    clip: OwnedFd,
    check: Option<OwnedFd>,
}

impl Descriptors {
    /// The descriptors, with the check's timer when `check` is true, or the error of the first
    /// that the kernel refused.
    pub(crate) fn new(check: bool) -> io::Result<Descriptors> {
        let wake = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?;
        let timer = monotonic_timer()?;
        let repeat = monotonic_timer()?;
        let clip = timerfd_create(
            TimerfdClockId::Boottime,
            TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
        )?;
        let check = if check {
            Some(monotonic_timer()?)
        } else {
            None
        };
        Ok(Descriptors {
            wake: Arc::new(wake),
            timer,
            repeat,
            clip,
            check,
        })
    }

    /// The signal that wakes the loop: one write to the `eventfd`, from any thread. The wake
    /// hook's latch sends it, and the render thread when a flush left requests to send, which
    /// the loop then flushes. A failed write is dropped: the counter holds 2^64 - 2 writes
    /// between two reads.
    pub(crate) fn wake_signal(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = Arc::clone(&self.wake);
        move || {
            let _ = io::write(&*wake, &1u64.to_ne_bytes());
        }
    }

    /// The wake `eventfd` itself, for a signal's handler, which can call no closure
    /// (`crate::end_signals`).
    pub(crate) fn wake_descriptor(&self) -> Arc<OwnedFd> {
        Arc::clone(&self.wake)
    }

    /// Sets, cancels or keeps the deadline timer.
    pub(crate) fn set_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.timer, setting)
    }

    /// Sets, cancels or keeps the held key's timer.
    pub(crate) fn set_repeat_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.repeat, setting)
    }

    /// Sets, cancels or keeps the clipboard's timer.
    pub(crate) fn set_clip_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.clip, setting)
    }

    /// The clipboard's `timerfd`, for the test that reads its clock from the kernel.
    #[cfg(test)]
    pub(crate) fn clip_timer(&self) -> BorrowedFd<'_> {
        self.clip.as_fd()
    }

    /// Sets the check's timer to fire once after `delay_ms`; nothing without one.
    pub(crate) fn set_check_timer(&self, delay_ms: u32) -> io::Result<()> {
        let Some(check) = &self.check else {
            return Ok(());
        };
        set(check, TimerSetting::of(NextWake::Deadline { delay_ms }))
    }

    /// Waits until `display` or one of the other descriptors is readable, with no timeout: the
    /// timers are the only clocks. With `unsent`, requests that did not fit in the socket wait
    /// to be sent, so room on `display` ends the wait too. A signal's interruption waits again.
    pub(crate) fn wait(&self, display: BorrowedFd<'_>, unsent: bool) -> io::Result<Ready> {
        let display_events = if unsent {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        // Without a check timer the last entry repeats the deadline timer and is not polled.
        let check = self.check.as_ref().unwrap_or(&self.timer);
        let polled = if self.check.is_some() { 6 } else { 5 };
        let mut fds = [
            PollFd::new(&display, display_events),
            PollFd::new(&*self.wake, PollFlags::IN),
            PollFd::new(&self.timer, PollFlags::IN),
            PollFd::new(&self.repeat, PollFlags::IN),
            PollFd::new(&self.clip, PollFlags::IN),
            PollFd::new(check, PollFlags::IN),
        ];
        loop {
            match poll(&mut fds[..polled], None) {
                Ok(_) => break,
                Err(Errno::INTR) => continue,
                Err(error) => return Err(error),
            }
        }
        // An error or hang-up on the display counts as readable, so its read reports it. Room
        // to write does not: a read with nothing to read waits for the other readers of the
        // connection, which the Vulkan driver is on the render thread.
        let readable = |fd: &PollFd<'_>| !fd.revents().difference(PollFlags::OUT).is_empty();
        Ok(Ready {
            display: readable(&fds[0]),
            wake: readable(&fds[1]),
            timer: readable(&fds[2]),
            repeat: readable(&fds[3]),
            clip: readable(&fds[4]),
            check: polled == 6 && readable(&fds[5]),
        })
    }

    /// Empties the `eventfd` after it woke the loop.
    pub(crate) fn drain_wake(&self) {
        drain(self.wake.as_fd());
    }

    /// Empties the deadline `timerfd` after it fired.
    pub(crate) fn drain_timer(&self) {
        drain(self.timer.as_fd());
    }

    /// Empties the held key's `timerfd` after it fired. False when it had not: an event read in
    /// the same turn set it anew, for another key, or cancelled it.
    pub(crate) fn drain_repeat(&self) -> bool {
        drain(self.repeat.as_fd())
    }

    /// Empties the clipboard's `timerfd` after it fired. False when it had not: a step in the same
    /// turn set it anew or cancelled it.
    pub(crate) fn drain_clip(&self) -> bool {
        drain(self.clip.as_fd())
    }

    /// Empties the check's `timerfd` after it fired.
    pub(crate) fn drain_check(&self) {
        if let Some(check) = &self.check {
            drain(check.as_fd());
        }
    }
}

/// A non-blocking `timerfd` on `CLOCK_MONOTONIC`, closed on exec.
fn monotonic_timer() -> io::Result<OwnedFd> {
    timerfd_create(
        TimerfdClockId::Monotonic,
        TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
    )
}

/// Sets, cancels or keeps `timer`, as a one-shot.
fn set(timer: &OwnedFd, setting: TimerSetting) -> io::Result<()> {
    let zero = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let value = match setting {
        TimerSetting::Keep => return Ok(()),
        TimerSetting::Cancel => zero,
        TimerSetting::Fire { secs, nanos } => Timespec {
            tv_sec: secs,
            tv_nsec: nanos,
        },
    };
    let once = Itimerspec {
        it_interval: zero,
        it_value: value,
    };
    timerfd_settime(timer, TimerfdTimerFlags::empty(), &once).map(drop)
}

/// Reads the 8-byte counter of an `eventfd` or `timerfd`; false when there was nothing to read
/// (`EAGAIN`), which is fine: the descriptor is non-blocking, and another read emptied it or a new
/// setting cleared it.
fn drain(fd: BorrowedFd<'_>) -> bool {
    let mut counter = [0u8; 8];
    io::read(fd, &mut counter).is_ok()
}
