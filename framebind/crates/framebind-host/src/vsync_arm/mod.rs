//! Decides when a desktop host asks its frame source for a tick and when it sets the deadline
//! timer, so that at rest nothing wakes the process.
//!
//! One arm is one tick (Wayland: one `wl_surface.frame` callback, X11: one Present notify, Windows:
//! one message of the vsync thread), and at most one is ever owed. A source cannot take a tick
//! back: after a frame that wants nothing, an owed tick draws nothing, unless a new arm takes it
//! over.
//!
//! An input that wants nothing leaves an armed source armed, since the frame may be wanted for
//! another reason.
//!
//! The timer rounds up, so it never fires before the deadline, and is capped at
//! [`MAX_DEADLINE_DELAY_MS`]. A wake that the cap cut short draws nothing and sets the timer again.
//!
//! Every tick asked for must reach [`VsyncArm::take_tick`]. If the source loses one (a surface was
//! made again), start over with [`VsyncArm::new`], or the arm waits forever.

/// The longest the deadline timer waits, in ms. Android's `HostActivity.kt` and the Apple
/// `FrameDriver` have the same limit.
pub const MAX_DEADLINE_DELAY_MS: u32 = 60_000;

const NS_PER_MS: u64 = 1_000_000;

/// What the host does with its frame source and its deadline timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextWake {
    /// Change nothing.
    Unchanged,
    /// Ask the source for one tick, and cancel the timer.
    Vsync,
    /// Set the timer, replacing any other. Do not ask for a tick.
    Deadline {
        /// The wait in ms, at most [`MAX_DEADLINE_DELAY_MS`]. 0 if the deadline has passed.
        delay_ms: u32,
    },
    /// Cancel the timer. The app is at rest.
    Nothing,
}

/// The state of one window's frame source and deadline timer. UI thread only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VsyncArm {
    /// The next tick draws.
    wanted: bool,
    /// The source was asked for a tick and has not sent it. Can be true while `wanted` is false.
    owed: bool,
    /// Never true while `wanted` is.
    timer_set: bool,
}

impl VsyncArm {
    /// Not armed, without a timer.
    pub const fn new() -> VsyncArm {
        VsyncArm {
            wanted: false,
            owed: false,
            timer_set: false,
        }
    }

    /// Whether the next tick draws.
    pub fn is_armed(&self) -> bool {
        self.wanted
    }

    /// Call after a frame. `wanted` says whether it wants another one. `deadline_ns` and `now_ns`
    /// are on the frame clock.
    pub fn after_frame(&mut self, wanted: bool, deadline_ns: Option<i64>, now_ns: i64) -> NextWake {
        if wanted {
            return self.arm();
        }
        self.wanted = false;
        self.wait_for(deadline_ns, now_ns)
    }

    /// Call after anything else that ran the app, such as an input. The arguments are those of
    /// [`VsyncArm::after_frame`].
    pub fn after_input(&mut self, wanted: bool, deadline_ns: Option<i64>, now_ns: i64) -> NextWake {
        if wanted {
            return self.arm();
        }
        if self.wanted {
            return NextWake::Unchanged;
        }
        self.wait_for(deadline_ns, now_ns)
    }

    /// Call for every tick of the source. Returns whether it draws a frame. After the frame call
    /// [`VsyncArm::after_frame`].
    pub fn take_tick(&mut self) -> bool {
        self.owed = false;
        std::mem::replace(&mut self.wanted, false)
    }

    /// Call when the deadline timer fired. A timer that was cancelled or replaced meanwhile changes
    /// nothing.
    pub fn deadline_reached(&mut self) -> NextWake {
        if !std::mem::replace(&mut self.timer_set, false) {
            return NextWake::Unchanged;
        }
        self.arm()
    }

    fn arm(&mut self) -> NextWake {
        self.timer_set = false;
        self.wanted = true;
        if self.owed {
            return NextWake::Unchanged;
        }
        self.owed = true;
        NextWake::Vsync
    }

    fn wait_for(&mut self, deadline_ns: Option<i64>, now_ns: i64) -> NextWake {
        let Some(deadline_ns) = deadline_ns else {
            self.timer_set = false;
            return NextWake::Nothing;
        };
        self.timer_set = true;
        NextWake::Deadline {
            delay_ms: delay_ms(deadline_ns, now_ns),
        }
    }
}

/// The wait in whole ms, rounded up, from 0 to [`MAX_DEADLINE_DELAY_MS`].
fn delay_ms(deadline_ns: i64, now_ns: i64) -> u32 {
    let wait_ns = deadline_ns.saturating_sub(now_ns).max(0).unsigned_abs();
    u32::try_from(wait_ns.div_ceil(NS_PER_MS))
        .map_or(MAX_DEADLINE_DELAY_MS, |ms| ms.min(MAX_DEADLINE_DELAY_MS))
}

#[cfg(test)]
mod tests;
