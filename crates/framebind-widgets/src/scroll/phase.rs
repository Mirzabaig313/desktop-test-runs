//! The scroll phase, and how a scroll view reports it
//! ([`ScrollView::on_phase`](crate::ScrollView::on_phase)).

use std::cell::{Cell, RefCell};

use framebind_core::{untrack, warn};

/// What moves a scroll view's content. Set a listener with
/// [`ScrollView::on_phase`](crate::ScrollView::on_phase).
///
/// A change of the phase is an event of the scroll: `Idle` to `Dragging` is the start of a drag,
/// and `Flinging` to `Idle` the end of a fling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollPhase {
    /// Nothing moves the content.
    Idle,
    /// A finger or a trackpad scroll moves the content or holds it.
    Dragging,
    /// The content moves on after a release.
    Flinging,
    /// The content springs back to an edge it went past.
    Bouncing,
    /// The app scrolls the content ([`ScrollHandle::animate_to`](crate::ScrollHandle::animate_to)).
    Animating,
}

pub(super) type PhaseListener = Box<dyn FnMut(ScrollPhase)>;

/// The most phases reported in a row. A listener that changes the phase in every call would
/// otherwise block the UI thread.
pub(super) const MAX_PHASE_TELLS: u32 = 8;

/// The phase last reported, and the listener.
pub(super) struct PhaseReport {
    told: Cell<ScrollPhase>,
    /// Taken out while it runs.
    listener: RefCell<Option<PhaseListener>>,
    /// Tells an empty slot whose listener is running from one without a listener.
    listens: bool,
    warned: Cell<bool>,
}

impl PhaseReport {
    /// Starts at `Idle`, which is not reported.
    pub(super) fn new(listener: Option<PhaseListener>) -> PhaseReport {
        PhaseReport {
            told: Cell::new(ScrollPhase::Idle),
            listens: listener.is_some(),
            listener: RefCell::new(listener),
            warned: Cell::new(false),
        }
    }

    /// Reports the phase that `now()` gives if it changed. Do not hold a borrow of the scroll.
    ///
    /// The listener may change the scroll. A call from inside it returns at once, and the loop here
    /// reports the change afterwards. After [`MAX_PHASE_TELLS`] phases the rest waits for the next
    /// call, with one warning.
    pub(super) fn tell(&self, now: impl Fn() -> ScrollPhase) {
        if !self.listens {
            return;
        }
        for _ in 0..MAX_PHASE_TELLS {
            let phase = now();
            if phase == self.told.get() {
                return;
            }
            let Some(mut f) = self.listener.take() else {
                // Called from inside the listener. The outer call reports the change.
                return;
            };
            self.told.set(phase);
            untrack(|| f(phase));
            *self.listener.borrow_mut() = Some(f);
        }
        if now() != self.told.get() && !self.warned.replace(true) {
            warn("ScrollPhaseLoop", u64::from(MAX_PHASE_TELLS));
        }
    }
}
