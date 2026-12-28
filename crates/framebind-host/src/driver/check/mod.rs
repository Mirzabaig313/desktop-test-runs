//! The check run of a desktop shell (`--check`). `scripts/build-desktop.sh` starts the app with it
//! and reads two lines from the log:
//!
//! - `presented=<n>`: the frames presented, once there is one and the app is at rest;
//! - `rest_frames=<n> rest_cpu_ticks=<n>`: the frames and empty ticks during the rest window after
//!   that, and the CPU time in clock ticks. Both must be 0.
//!
//! The rest window opens once the app has been at rest for [`CHECK_SETTLE_MS`], so that start-up work
//! on other threads (the system's text and window services, the plugins) is over.
//!
//! A clock interrupt that hits the check's own wake counts as one tick, so a run can fail once on a
//! loaded machine. A second failure means that something wakes the app at rest.

use std::ffi::OsString;

/// How often the check looks for its first frame, in ms.
pub const CHECK_POLL_MS: u32 = 100;

/// How long the app must be at rest before the rest window opens, in ms.
pub const CHECK_SETTLE_MS: u32 = 1_000;

/// How long the app must rest, in ms. It has to fit in the build script's 20 s with the start.
pub const CHECK_REST_WINDOW_MS: u32 = 10_000;

const CHECK_ARGUMENT: &str = "--check";

/// Logged when the CPU time cannot be read. The run fails.
pub const CPU_TICKS_UNREADABLE_LINE: &str = "check_error=CpuTicks";

/// What the check reads from the host when its timer fires.
#[derive(Clone, Copy, Debug)]
pub struct CheckCounts {
    /// `HostCore::presented_frames`, `u64::MAX` while nothing draws.
    pub presented: u64,
    /// `HostCore::submitted_frames`.
    pub submitted: u64,
    /// `Driver::empty_ticks`.
    pub empty_ticks: u64,
    /// Whether the app wants no frame and has no deadline.
    pub at_rest: bool,
}

/// What the check's timer does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStep {
    /// Fire again in `delay_ms`.
    Again {
        /// The wait, in ms.
        delay_ms: u32,
    },
    /// Close the window.
    Finish,
}

impl CheckCounts {
    /// Frames and empty ticks, which must not grow in the rest window.
    fn frames(self) -> u64 {
        self.submitted.saturating_add(self.empty_ticks)
    }
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    /// For a presented frame, and for the app to rest.
    Waiting,
    /// At rest, with these frames so far. A new frame starts the wait again.
    Settling {
        frames: u64,
    },
    /// The counts at the start of the rest window.
    Resting {
        frames: u64,
        cpu_ticks: u64,
    },
    Done,
}

/// The state of a check run.
#[derive(Debug)]
pub struct CheckRun {
    phase: Phase,
}

impl CheckRun {
    /// A check that waits for its first frame.
    pub const fn new() -> CheckRun {
        CheckRun {
            phase: Phase::Waiting,
        }
    }

    /// Advances the check when its timer fires. `cpu_ticks` reads the process's CPU time.
    pub fn timer_fired(
        &mut self,
        counts: CheckCounts,
        cpu_ticks: impl FnOnce() -> Option<u64>,
        info: &dyn Fn(&str),
    ) -> CheckStep {
        match self.phase {
            Phase::Waiting | Phase::Settling { .. } => {
                // A frame that the render thread still holds would count in the rest window.
                let presented =
                    counts.presented != u64::MAX && counts.presented >= counts.submitted.max(1);
                if !(presented && counts.at_rest) {
                    self.phase = Phase::Waiting;
                    return CheckStep::Again {
                        delay_ms: CHECK_POLL_MS,
                    };
                }
                let frames = counts.frames();
                if !matches!(self.phase, Phase::Settling { frames: before } if before == frames) {
                    self.phase = Phase::Settling { frames };
                    return CheckStep::Again {
                        delay_ms: CHECK_SETTLE_MS,
                    };
                }
                let Some(ticks) = cpu_ticks() else {
                    return self.unreadable(info);
                };
                info(&format!("presented={}", counts.presented));
                self.phase = Phase::Resting {
                    frames,
                    cpu_ticks: ticks,
                };
                CheckStep::Again {
                    delay_ms: CHECK_REST_WINDOW_MS,
                }
            }
            Phase::Resting {
                frames,
                cpu_ticks: since,
            } => {
                let Some(ticks) = cpu_ticks() else {
                    return self.unreadable(info);
                };
                let frames = counts.frames().saturating_sub(frames);
                let ticks = ticks.saturating_sub(since);
                info(&format!("rest_frames={frames} rest_cpu_ticks={ticks}"));
                self.phase = Phase::Done;
                CheckStep::Finish
            }
            Phase::Done => CheckStep::Finish,
        }
    }

    fn unreadable(&mut self, info: &dyn Fn(&str)) -> CheckStep {
        info(CPU_TICKS_UNREADABLE_LINE);
        self.phase = Phase::Done;
        CheckStep::Finish
    }
}

impl Default for CheckRun {
    fn default() -> CheckRun {
        CheckRun::new()
    }
}

/// Whether the arguments, the program's name first, ask for the check run.
pub fn check_requested(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter().skip(1).any(|arg| arg == CHECK_ARGUMENT)
}

#[cfg(test)]
mod tests;
