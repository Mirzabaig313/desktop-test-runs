//! The arming of a desktop host's frame source: one state machine that each desktop host drives
//! with its own source's events, so every desktop source asks for frames by the same rule
//! (`docs/host-contract.md` §3).
//!
//! An arm is one tick: the host asks its source for one tick per arm (Wayland: one
//! `wl_surface.frame` callback; X11: one Present notify; Windows: one message from the vsync
//! thread). The rule is the Apple `FrameDriver`'s and Android's `scheduleFrame`'s:
//!
//! - A wanted answer arms the source once: while a tick is owed, another wanted answer asks for
//!   nothing more. It cancels the deadline timer.
//! - A frame that wants nothing disarms the source and sets the timer for the app's next
//!   deadline, or nothing. A tick already asked for stays owed, since the source cannot take it
//!   back: it draws nothing if it comes while the source is disarmed, and a wanted answer before
//!   it comes takes it as its own instead of asking for a second one. So the source never has
//!   more than one tick asked, and the app draws once per tick.
//! - Any other call that wants nothing (an input, a plugin delivery) leaves an armed source
//!   armed: the owed frame may be for a reason the call does not report (fonts still owed, a
//!   colour change, plugin work), and that frame's answer decides. Unarmed, it sets the timer as
//!   a frame does.
//! - The timer is one wake, rounded up to whole ms so it never fires before the deadline, and
//!   capped at [`MAX_DEADLINE_DELAY_MS`]. Its wake arms one tick; a frame at a wake the cap cut
//!   short draws nothing, and its answer sets the timer again for what is left.
//!
//! At rest the source is unarmed and no timer is set, so nothing wakes the process. The state
//! machine reads no clock and allocates nothing; the host passes the frame clock's time.
//!
//! The host's duty: every tick it asked for reaches [`VsyncArm::take_tick`]. A host whose source
//! drops an asked tick (a surface destroyed and made again) starts over with
//! [`VsyncArm::new`]; otherwise the arm waits for a tick that never comes and asks for none.

/// The longest the deadline timer waits, in ms: 60 s (`docs/host-contract.md` §3 step 5). The
/// twin of Android's `MAX_DEADLINE_DELAY_MS` in `HostActivity.kt` and of the Apple
/// `FrameDriver`'s `longestWaitMilliseconds`.
pub const MAX_DEADLINE_DELAY_MS: u32 = 60_000;

const NS_PER_MS: u64 = 1_000_000;

/// What the host does with its frame source and its deadline timer after a call into
/// [`VsyncArm`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextWake {
    /// The source and the timer stay as they are.
    Unchanged,
    /// Ask the source for one tick, and cancel the deadline timer.
    Vsync,
    /// Ask the source for no new tick (one already owed draws nothing), and set the deadline
    /// timer to fire in `delay_ms`, in place of any timer set.
    Deadline {
        /// The wait, in ms: at most [`MAX_DEADLINE_DELAY_MS`], and 0 for a deadline already
        /// passed.
        delay_ms: u32,
    },
    /// Ask the source for no new tick and cancel the timer: the app is at rest (one already
    /// owed draws nothing).
    Nothing,
}

/// Whether a desktop host's frame source is armed and its deadline timer set (module docs).
/// One per window, on the UI thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VsyncArm {
    /// A frame is wanted: the next tick draws.
    wanted: bool,
    /// A tick is owed: the source was asked for one and has not sent it. It can be true while
    /// `wanted` is false, after a frame that wanted nothing.
    owed: bool,
    /// The deadline timer is set and has not fired. Never true while `wanted` is.
    timer_set: bool,
}

impl VsyncArm {
    /// An unarmed source with no timer.
    pub const fn new() -> VsyncArm {
        VsyncArm {
            wanted: false,
            owed: false,
            timer_set: false,
        }
    }

    /// Whether the source is armed: a frame is wanted, so the next tick draws.
    pub fn is_armed(&self) -> bool {
        self.wanted
    }

    /// What wakes the app next after a frame, from the frame's answer: `wanted` (the host's
    /// frame function said a next frame is wanted), the next deadline on the frame clock
    /// (`App::next_deadline_ns`, or the host's own minimum of it) and `now_ns`, the frame clock
    /// now. A frame that wants nothing disarms the source; a tick already asked for stays owed.
    pub fn after_frame(&mut self, wanted: bool, deadline_ns: Option<i64>, now_ns: i64) -> NextWake {
        if wanted {
            return self.arm();
        }
        self.wanted = false;
        self.wait_for(deadline_ns, now_ns)
    }

    /// What wakes the app next after any other call into it (an input, a plugin delivery, a
    /// settings change), from its answer, as [`VsyncArm::after_frame`] reads them. A call that
    /// wants nothing leaves an armed source armed.
    pub fn after_input(&mut self, wanted: bool, deadline_ns: Option<i64>, now_ns: i64) -> NextWake {
        if wanted {
            return self.arm();
        }
        if self.wanted {
            return NextWake::Unchanged;
        }
        self.wait_for(deadline_ns, now_ns)
    }

    /// Whether the tick the source just sent draws a frame: true once for each arm, which the
    /// tick ends. A tick that comes after the arm was dropped (a Wayland frame callback cannot
    /// be taken back) is false. Either way the tick is no longer owed. The frame's answer,
    /// through [`VsyncArm::after_frame`], arms the source again.
    pub fn take_tick(&mut self) -> bool {
        self.owed = false;
        std::mem::replace(&mut self.wanted, false)
    }

    /// What wakes the app next when the deadline timer fired: one tick, or nothing new for the
    /// wake of a timer that was already cancelled or replaced by a tick.
    pub fn deadline_reached(&mut self) -> NextWake {
        if !std::mem::replace(&mut self.timer_set, false) {
            return NextWake::Unchanged;
        }
        self.arm()
    }

    /// Arms the source and drops the timer, asking for a tick only when none is owed.
    fn arm(&mut self) -> NextWake {
        self.timer_set = false;
        self.wanted = true;
        if self.owed {
            return NextWake::Unchanged;
        }
        self.owed = true;
        NextWake::Vsync
    }

    /// The timer for `deadline_ns`, or none, while the source is disarmed.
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

/// The wait from `now_ns` to `deadline_ns` in whole ms, rounded up, from 0 for a deadline passed
/// to [`MAX_DEADLINE_DELAY_MS`].
fn delay_ms(deadline_ns: i64, now_ns: i64) -> u32 {
    let wait_ns = deadline_ns.saturating_sub(now_ns).max(0).unsigned_abs();
    u32::try_from(wait_ns.div_ceil(NS_PER_MS))
        .map_or(MAX_DEADLINE_DELAY_MS, |ms| ms.min(MAX_DEADLINE_DELAY_MS))
}

#[cfg(test)]
mod tests;
