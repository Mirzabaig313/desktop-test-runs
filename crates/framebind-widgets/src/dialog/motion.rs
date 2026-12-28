//! Android's Material dialog motion (`Animation.Material.Dialog`: `popup_enter_material.xml` and
//! `popup_exit_material.xml`).
//!
//! A motion that turns round starts from the pose the dialog has. The pose holds both values
//! because the enter and the exit have different offsets at the same opacity.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{Easing, Signal, Ticker, signal};

const ENTER_MS: u32 = 220;
const EXIT_MS: u32 = 150;
/// The card starts this far below its place.
const ENTER_OFFSET_DP: f32 = 20.0;
/// The card ends this far from its place. Negative is up.
const EXIT_OFFSET_DP: f32 = -10.0;
/// An element at opacity 0 is left out of the accessibility tree. This opacity rounds to 0 on the
/// screen and keeps the dialog in the tree while it opens.
pub(super) const MIN_OPACITY: f32 = 0.001;
/// The opacity of the dialog and how far below its place the card is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    opacity: f32,
    offset_dp: f32,
}

const SHOWN: Pose = Pose {
    opacity: 1.0,
    offset_dp: 0.0,
};
const ENTER_FROM: Pose = Pose {
    opacity: 0.0,
    offset_dp: ENTER_OFFSET_DP,
};
const EXIT_TO: Pose = Pose {
    opacity: 0.0,
    offset_dp: EXIT_OFFSET_DP,
};

impl Pose {
    /// The pose `progress` of the way (0 to 1) to `to`. At 1 it is exactly `to`.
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

pub(super) struct Motion {
    pose: Signal<Pose>,
    /// True from the start of a close until the dialog is open again or gone.
    pub(super) leaving: Signal<bool>,
    /// Counts the exits that ended.
    pub(super) gone: Signal<u32>,
    /// How far through the motion's time, 0 to 1.
    fraction: Cell<f32>,
    entering: Cell<bool>,
    from: Cell<Pose>,
    to: Cell<Pose>,
    /// Open, or on its way out.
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

    /// The opacity of the scrim and the card.
    pub(super) fn opacity(&self) -> f32 {
        self.pose.with(|p| p.opacity).max(MIN_OPACITY)
    }

    /// How far below its place the card is drawn, in dp.
    pub(super) fn offset_dp(&self) -> f32 {
        self.pose.with(|p| p.offset_dp)
    }

    pub(super) fn is_on_screen(&self) -> bool {
        self.on_screen.get()
    }

    /// Starts from below its place, or from the current pose when it was on its way out.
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

    /// Ends a running exit at once, because another dialog is open.
    pub(super) fn end_exit(&self, ticker: Ticker) {
        if !self.on_screen.get() || !self.leaving.get_untracked() {
            return;
        }
        ticker.stop();
        self.pose.set(EXIT_TO);
        self.on_screen.set(false);
        self.gone.update(|n| *n += 1);
    }

    fn start(&self, entering: bool, from: Pose, to: Pose, ticker: Ticker) {
        self.entering.set(entering);
        self.from.set(from);
        self.to.set(to);
        self.fraction.set(0.0);
        self.pose.set(from);
        ticker.start();
    }

    /// Returns false once the motion has ended.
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
