//! The scroll phase: what moves the content of a scroll view, told to the listener set with
//! [`ScrollView::on_phase`](crate::ScrollView::on_phase) once per change.

use std::cell::{Cell, RefCell};

use framebind_core::{untrack, warn};

/// What moves a scroll view's content. A listener set with
/// [`ScrollView::on_phase`](crate::ScrollView::on_phase) or
/// [`VirtualList::on_phase`](crate::VirtualList::on_phase) hears each change, so the changes are
/// the scroll's events: `Idle` to `Dragging` is a drag's start, `Dragging` to another phase its
/// end, `Flinging` to `Idle` or `Bouncing` a fling's end (and `Flinging` to `Dragging` a fling a
/// touch or a trackpad scroll stopped), `Bouncing` to `Idle` a bounce's end, and `Animating` to
/// `Idle` an animated scroll's end.
///
/// Not the scroll input's phase ([`framebind_core::ScrollInputPhase`]), which says where a wheel or
/// trackpad event is in its own gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollPhase {
    /// Nothing moves the content.
    Idle,
    /// A finger, or a trackpad scroll, moves the content or holds it still.
    Dragging,
    /// The content moves on by itself after a release: on the framework's spline or decay, or on
    /// a fling the host runs.
    Flinging,
    /// A spring brings the content back to an edge it went past.
    Bouncing,
    /// An animated scroll the app asked for moves the content
    /// ([`ScrollHandle::animate_to`](crate::ScrollHandle::animate_to)).
    Animating,
}

/// The listener a scroll view tells its phase to.
pub(super) type PhaseListener = Box<dyn FnMut(ScrollPhase)>;

/// The most phases one [`PhaseReport::tell`] tells. A listener that changes the phase each time
/// it is called would otherwise keep the UI thread in the loop; past this, the change waits for
/// the next event or frame, and the view warns once (`ScrollPhaseLoop`).
pub(super) const MAX_PHASE_TELLS: u32 = 8;

/// The phase a scroll view last told, and its listener.
pub(super) struct PhaseReport {
    told: Cell<ScrollPhase>,
    /// The listener, out of its slot while it runs.
    listener: RefCell<Option<PhaseListener>>,
    /// A listener was set: an empty slot then means it is running.
    listens: bool,
    /// A tell stopped at [`MAX_PHASE_TELLS`] once, and said so.
    warned: Cell<bool>,
}

impl PhaseReport {
    /// A report that has told `Idle`, the phase of a new scroll, to `listener`.
    pub(super) fn new(listener: Option<PhaseListener>) -> PhaseReport {
        PhaseReport {
            told: Cell::new(ScrollPhase::Idle),
            listens: listener.is_some(),
            listener: RefCell::new(listener),
            warned: Cell::new(false),
        }
    }

    /// Tells the listener the phase `now()` gives, when it is not the phase told last. Call
    /// with no borrow of the scroll held.
    ///
    /// The listener is taken out of its slot while it runs, so no borrow is held during it. It
    /// may change the scroll: a tell from inside it returns at once, and the loop here tells the
    /// phase that stands after it, so a change it makes is told, once. It runs untracked, so an
    /// effect that tells subscribes to nothing the listener reads.
    ///
    /// At most [`MAX_PHASE_TELLS`] phases are told per call. Past that the phase told last
    /// stays recorded, so the next tell tells the phase that stands then, and the first time
    /// it happens a `ScrollPhaseLoop` warning carries the count told.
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
                // Called from inside the listener: the running tell takes the change.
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
