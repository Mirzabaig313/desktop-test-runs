//! The dialog's motion, as Android's Material platform dialog has it (`Animation.Material.Dialog`,
//! that is `popup_enter_material.xml` and `popup_exit_material.xml`, read from the android-36
//! platform with aapt2; a SurfaceFlinger layers trace of the platform dialog on the Poco X8 Pro
//! matches them: `benchmarks/results/android/2026-12-03-poco-dialog-motion.md`).
//!
//! - **Enter:** over 220 ms (`config_activityDefaultDur`) along cubic-bezier(0.2, 0, 0, 1)
//!   (`@interpolator/standard`), the opacity goes from 0 to 1 and the card from 20 dp below its
//!   place to its place.
//! - **Exit:** over 150 ms (`config_activityShortDur`) along cubic-bezier(0.3, 0, 1, 1)
//!   (`@interpolator/standard_accelerate`), the opacity goes from 1 to 0 and the card from its
//!   place to 10 dp above it.
//!
//! There is no scale. In each direction the opacity and the offset share one progress value. The
//! scrim and the card share the opacity; only the card moves.
//!
//! A motion that turns round does not start from the rest pose of its direction. It starts from
//! the opacity and the offset the dialog has at that moment and ends at its own target, so
//! neither jumps: at the same opacity the enter's offset and the exit's differ, so reading the
//! offset from the opacity would jump at a turn. The pose is one signal written in place, and the
//! ticker asks for no frame once the motion ends.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Easing, Signal, Ticker, signal};

/// How long the enter lasts, in ms.
const ENTER_MS: u32 = 220;
/// How long the exit lasts, in ms.
const EXIT_MS: u32 = 150;
/// How far below its place the card starts its enter, in dp.
const ENTER_OFFSET_DP: f32 = 20.0;
/// How far the card goes from its place in its exit, in dp: negative is up.
const EXIT_OFFSET_DP: f32 = -10.0;
/// The lowest opacity the dialog is drawn with. An element at opacity 0 is left out of the
/// accessibility tree, so a dialog that has just started to open (or has all but closed) keeps
/// this much: its alpha rounds to 0 in the scene, so nothing shows, and its nodes stay.
pub(super) const MIN_OPACITY: f32 = 0.001;
/// How the dialog looks at one moment: its opacity, and how far below its place the card is
/// drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    opacity: f32,
    offset_dp: f32,
}

/// Open and at rest: opaque, in its place.
const SHOWN: Pose = Pose {
    opacity: 1.0,
    offset_dp: 0.0,
};
/// Where an enter from a closed dialog starts.
const ENTER_FROM: Pose = Pose {
    opacity: 0.0,
    offset_dp: ENTER_OFFSET_DP,
};
/// Where an exit ends.
const EXIT_TO: Pose = Pose {
    opacity: 0.0,
    offset_dp: EXIT_OFFSET_DP,
};

impl Pose {
    /// The pose `progress` of the way (0..=1) from this one to `to`. At 1 it is `to` itself, so
    /// a motion ends at its target exactly.
    fn toward(self, to: Pose, progress: f32) -> Pose {
        if progress >= 1.0 {
            return to;
        }
        Pose {
            opacity: self.opacity + (to.opacity - self.opacity) * progress,
            offset_dp: self.offset_dp + (to.offset_dp - self.offset_dp) * progress,
        }
    }
}

/// The dialog's motion state.
pub(super) struct Motion {
    /// What the dialog looks like now; written once a step.
    pose: Signal<Pose>,
    /// True from the moment a close starts until the dialog is open again or gone: the dialog
    /// is on screen but no longer the user's.
    pub(super) leaving: Signal<bool>,
    /// Counts the exits that ended, so what shows the dialog drops it.
    pub(super) gone: Signal<u32>,
    /// How far through the current motion's time, 0..=1.
    fraction: Cell<f32>,
    entering: Cell<bool>,
    /// The pose the current motion started from, and the one it ends at.
    from: Cell<Pose>,
    to: Cell<Pose>,
    /// Whether the dialog is on screen: open, or on its way out.
    on_screen: Cell<bool>,
}

impl Motion {
    pub(super) fn new() -> Rc<Motion> {
        Rc::new(Motion {
            pose: signal(EXIT_TO),
            leaving: signal(false),
            gone: signal(0),
            fraction: Cell::new(1.0),
            entering: Cell::new(false),
            from: Cell::new(EXIT_TO),
            to: Cell::new(EXIT_TO),
            on_screen: Cell::new(false),
        })
    }

    /// The opacity to draw the dialog with (the scrim and the card), following the motion.
    pub(super) fn opacity(&self) -> f32 {
        self.pose.with(|p| p.opacity).max(MIN_OPACITY)
    }

    /// How far below its place to draw the card, in dp: 0 exactly once the enter ends.
    pub(super) fn offset_dp(&self) -> f32 {
        self.pose.with(|p| p.offset_dp)
    }

    /// Whether the dialog is on screen: open, or still on its way out.
    pub(super) fn is_on_screen(&self) -> bool {
        self.on_screen.get()
    }

    /// Starts opening: from below its place when it was closed, from the pose it has now when
    /// it was on its way out. With `reduce_motion` it is open at once.
    pub(super) fn open(&self, reduce_motion: bool, ticker: Ticker) {
        self.leaving.set(false);
        let was_on_screen = self.on_screen.replace(true);
        if reduce_motion {
            ticker.stop();
            self.pose.set(SHOWN);
            return;
        }
        let from = if was_on_screen {
            self.pose.get_untracked()
        } else {
            ENTER_FROM
        };
        self.start(true, from, SHOWN, ticker);
    }

    /// Starts closing, from the pose it has now. With `reduce_motion` it is gone at once.
    pub(super) fn close(&self, reduce_motion: bool, ticker: Ticker) {
        self.leaving.set(true);
        if reduce_motion {
            ticker.stop();
            self.pose.set(EXIT_TO);
            self.on_screen.set(false);
            return;
        }
        self.start(false, self.pose.get_untracked(), EXIT_TO, ticker);
    }

    /// Ends an exit at once: another dialog is open, and a dialog in its exit takes no input
    /// and dims nothing over one that is open. It does nothing for a dialog that is not
    /// on its way out.
    pub(super) fn end_exit(&self, ticker: Ticker) {
        if !self.on_screen.get() || !self.leaving.get_untracked() {
            return;
        }
        ticker.stop();
        self.pose.set(EXIT_TO);
        self.on_screen.set(false);
        self.gone.update(|n| *n += 1);
    }

    /// Starts a motion from `from` to `to` and wakes the ticker. It replaces a motion that is
    /// running, so a caller that turns round passes the pose the dialog has.
    fn start(&self, entering: bool, from: Pose, to: Pose, ticker: Ticker) {
        self.entering.set(entering);
        self.from.set(from);
        self.to.set(to);
        self.fraction.set(0.0);
        self.pose.set(from);
        ticker.start();
    }

    /// Steps the motion `dt_ms` on: false once it has ended.
    pub(super) fn step(&self, dt_ms: f32) -> bool {
        let entering = self.entering.get();
        let length_ms = if entering { ENTER_MS } else { EXIT_MS };
        let t = (self.fraction.get() + dt_ms / length_ms as f32).min(1.0);
        self.fraction.set(t);
        let progress = if entering {
            Easing::Standard.ease(t)
        } else {
            Easing::StandardAccelerate.ease(t)
        };
        let next = self.from.get().toward(self.to.get(), progress);
        self.pose.update(|pose| *pose = next);
        if t < 1.0 {
            return true;
        }
        if !entering {
            self.on_screen.set(false);
            self.gone.update(|n| *n += 1);
        }
        false
    }
}
