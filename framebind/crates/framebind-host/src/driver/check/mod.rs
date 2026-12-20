//! The check run of a desktop shell (`--check`, desktop spec §17.3): the build script starts the
//! app with the argument and reads two lines from the log, in this form (`read_check_verdict` in
//! `scripts/build-desktop.sh`):
//!
//! - `presented=<n>`: the frames presented, once at least one is and the app is at rest;
//! - `rest_frames=<n> rest_cpu_ticks=<n>`: the frames drawn plus the ticks that drew nothing,
//!   and the process's CPU time in the shell's clock ticks (Linux: `utime` plus `stime` of
//!   `/proc/self/stat`; Windows: the kernel and user time of `GetProcessTimes`, in ticks of
//!   10 ms), over the rest window after it. A tick that draws nothing is a wake the app had no use for, too
//!   short for a clock tick to show. A pass needs both 0 (`docs/host-contract.md` §3).
//!
//! The CPU time counts in whole ticks, charged when a clock interrupt finds a thread of the
//! process running: one interrupt in the rest window that finds the check's own last wake, or a
//! thread the system runs for the process, reads 1, so a run can fail once on a loaded machine.
//! The rule stays 0: a second failure is a wake at rest.
//!
//! The run then closes the window and exits. The shell's timer for the check polls every
//! [`CHECK_POLL_MS`] until the first line, which waits until every frame handed over was
//! presented, then fires once at the end of the rest window, so the window holds one wake of the
//! check's own. A normal start (no argument) has no check timer.

use std::ffi::OsString;

/// How often the check looks for its first frame, in ms.
pub const CHECK_POLL_MS: u32 = 100;

/// How long the app must rest, in ms: within the build script's 20 s with the start.
pub const CHECK_REST_WINDOW_MS: u32 = 10_000;

/// The argument that turns the check run on.
const CHECK_ARGUMENT: &str = "--check";

/// The line when the process's CPU time cannot be read: no verdict, so the run fails.
pub const CPU_TICKS_UNREADABLE_LINE: &str = "check_error=CpuTicks";

/// The numbers the check reads from the host when its timer fires.
#[derive(Clone, Copy, Debug)]
pub struct CheckCounts {
    /// `HostCore::presented_frames`: `u64::MAX` while nothing draws.
    pub presented: u64,
    /// `HostCore::submitted_frames`: the frames handed to the renderer.
    pub submitted: u64,
    /// `Driver::empty_ticks`: the ticks that drew nothing.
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
    /// The check is over: close the window.
    Finish,
}

impl CheckCounts {
    /// The frames drawn and the ticks that drew none: what a rest window must hold 0 of.
    fn frames(self) -> u64 {
        self.submitted.saturating_add(self.empty_ticks)
    }
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    /// Waiting for a presented frame and rest.
    Waiting,
    /// In the rest window, which began at these counts.
    Resting {
        frames: u64,
        cpu_ticks: u64,
    },
    Done,
}

/// The check run's state (module docs).
#[derive(Debug)]
pub struct CheckRun {
    phase: Phase,
}

impl CheckRun {
    /// A check waiting for its first presented frame.
    pub const fn new() -> CheckRun {
        CheckRun {
            phase: Phase::Waiting,
        }
    }

    /// The check's timer fired with `counts`; `cpu_ticks` reads the process's CPU time. Its
    /// lines go to `info`.
    pub fn timer_fired(
        &mut self,
        counts: CheckCounts,
        cpu_ticks: impl FnOnce() -> Option<u64>,
        info: &dyn Fn(&str),
    ) -> CheckStep {
        match self.phase {
            Phase::Waiting => {
                // A frame the render thread still holds would draw inside the rest window.
                let presented =
                    counts.presented != u64::MAX && counts.presented >= counts.submitted.max(1);
                if !(presented && counts.at_rest) {
                    return CheckStep::Again {
                        delay_ms: CHECK_POLL_MS,
                    };
                }
                let Some(ticks) = cpu_ticks() else {
                    return self.unreadable(info);
                };
                info(&format!("presented={}", counts.presented));
                self.phase = Phase::Resting {
                    frames: counts.frames(),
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

/// Whether the process's arguments, its own name first, ask for the check run.
pub fn check_requested(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter().skip(1).any(|arg| arg == CHECK_ARGUMENT)
}

#[cfg(test)]
mod tests;
