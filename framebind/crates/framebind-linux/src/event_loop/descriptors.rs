//! The descriptors themselves, and the clocks.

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

/// `CLOCK_MONOTONIC` in ns, the clock of every time the driver takes.
pub(crate) fn now_ns() -> i64 {
    ns_of(ClockId::Monotonic)
}

/// `CLOCK_BOOTTIME` in ns, the clipboard's clock. It counts suspended time, so a sensitive clip is
/// cleared on time after a suspend.
pub(crate) fn boot_ns() -> i64 {
    ns_of(ClockId::Boottime)
}

fn ns_of(clock: ClockId) -> i64 {
    let now = clock_gettime(clock);
    now.tv_sec
        .saturating_mul(1_000_000_000)
        .saturating_add(now.tv_nsec)
}

pub(crate) fn boot_ms() -> i64 {
    boot_ns() / 1_000_000
}

/// Which descriptors are readable. None is when the wait ended because the display has room again.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ready {
    pub(crate) display: bool,
    pub(crate) wake: bool,
    pub(crate) timer: bool,
    /// The held key's timer.
    pub(crate) repeat: bool,
    /// The timer that clears a sensitive clip.
    pub(crate) clip: bool,
    /// The timer of a check run (`framebind_host::driver::check`).
    pub(crate) check: bool,
}

/// All are non-blocking and closed on exec.
///
/// A held key has its own timer because the deadline timer is cancelled whenever a frame is asked
/// for, which happens at each repeat.
pub(crate) struct Descriptors {
    /// Shared with the wake hook, which can outlive the loop on another thread.
    wake: Arc<OwnedFd>,
    timer: OwnedFd,
    repeat: OwnedFd,
    /// On `CLOCK_BOOTTIME`, see [`boot_ns`].
    clip: OwnedFd,
    check: Option<OwnedFd>,
}

impl Descriptors {
    /// `check` adds the timer of a check run.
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

    /// A function that wakes the loop from any thread. A failed write is ignored, since a full
    /// counter wakes the loop too.
    pub(crate) fn wake_signal(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = Arc::clone(&self.wake);
        move || {
            let _ = io::write(&*wake, &1u64.to_ne_bytes());
        }
    }

    /// The wake `eventfd` for the signal handler, which cannot call a closure.
    pub(crate) fn wake_descriptor(&self) -> Arc<OwnedFd> {
        Arc::clone(&self.wake)
    }

    pub(crate) fn set_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.timer, setting)
    }

    pub(crate) fn set_repeat_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.repeat, setting)
    }

    pub(crate) fn set_clip_timer(&self, setting: TimerSetting) -> io::Result<()> {
        set(&self.clip, setting)
    }

    #[cfg(test)]
    pub(crate) fn clip_timer(&self) -> BorrowedFd<'_> {
        self.clip.as_fd()
    }

    /// Does nothing outside a check run.
    pub(crate) fn set_check_timer(&self, delay_ms: u32) -> io::Result<()> {
        let Some(check) = &self.check else {
            return Ok(());
        };
        set(check, TimerSetting::of(NextWake::Deadline { delay_ms }))
    }

    /// Waits without a timeout until a descriptor is readable. `unsent` also waits for room on
    /// `display`, for requests that did not fit.
    pub(crate) fn wait(&self, display: BorrowedFd<'_>, unsent: bool) -> io::Result<Ready> {
        let display_events = if unsent {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        // Without a check timer the last entry is a placeholder that is not polled.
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
        // An error or hang-up counts as readable, so the read reports it. Room to write must not: a
        // read with nothing to read would wait for the Vulkan driver, which reads the same
        // connection on the render thread.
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

    pub(crate) fn drain_wake(&self) {
        drain(self.wake.as_fd());
    }

    pub(crate) fn drain_timer(&self) {
        drain(self.timer.as_fd());
    }

    /// False if the timer had not fired after all: an event in the same turn set or cancelled it.
    pub(crate) fn drain_repeat(&self) -> bool {
        drain(self.repeat.as_fd())
    }

    /// False if the timer had not fired after all, as in [`drain_repeat`](Self::drain_repeat).
    pub(crate) fn drain_clip(&self) -> bool {
        drain(self.clip.as_fd())
    }

    pub(crate) fn drain_check(&self) {
        if let Some(check) = &self.check {
            drain(check.as_fd());
        }
    }
}

fn monotonic_timer() -> io::Result<OwnedFd> {
    timerfd_create(
        TimerfdClockId::Monotonic,
        TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
    )
}

/// Applies `setting` as a one-shot.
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

/// Reads the counter of an `eventfd` or `timerfd`. False if there was nothing to read.
fn drain(fd: BorrowedFd<'_>) -> bool {
    let mut counter = [0u8; 8];
    io::read(fd, &mut counter).is_ok()
}
