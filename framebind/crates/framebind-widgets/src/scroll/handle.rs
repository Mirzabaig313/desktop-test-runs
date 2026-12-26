//! Scroll handles: a value an app keeps so that its code can move a scroll view or a list
//! later (a "back to top" button, a jump to a search result), at once or animated.

use std::fmt;
use std::rc::Rc;

use framebind_core::{Signal, on_cleanup, signal, untrack};

use super::view::Control;

/// A handle that moves the content of the scroll view, list or grid it is bound to
/// ([`ScrollView::handle`](crate::ScrollView::handle),
/// [`VirtualList::handle`](crate::VirtualList::handle),
/// [`VirtualGrid::handle`](crate::VirtualGrid::handle)): a jump, as a write of its offset
/// signal does, or an animated scroll.
///
/// `Copy`; made in the current scope, like a signal, and it dies with that scope. A call on a
/// handle bound to nothing (never bound, its view gone, or its scope gone) does nothing. Bound
/// twice, it moves the view bound last. The calls run at once, in the handler or effect that
/// makes them: the offset signal reads the new offset after it, and the view's
/// [phase listener](crate::ScrollView::on_phase) hears a change it makes (a listener's own call
/// is told after the listener returns).
///
/// - [`ScrollHandle::jump_to`] jumps, clamped to the range, stopping any motion.
/// - [`ScrollHandle::animate_to`] springs the content to the target, clamped to the range, as
///   Compose's `animateScrollTo` does (critically damped, stiffness 1,500), and tells
///   [`ScrollPhase::Animating`](crate::ScrollPhase::Animating). A target more than three
///   viewports away is jumped to three viewports short of it first, so an animated scroll to
///   the far end of a long list builds a few screens of rows, not every row on the way. With
///   [`Env::reduce_motion`](framebind_core::Env::reduce_motion) it jumps. A touch, a wheel step,
///   an accessibility page, a caret reveal or a jump stops it, as they stop a fling.
/// - [`ScrollHandle::jump_to_row`] and [`ScrollHandle::animate_to_row`] bring a list's row to
///   the top of the viewport (as near as the range allows); on a plain scroll view they do
///   nothing. On a [grid](crate::virtual_grid) the index is a cell's, and the row that holds it
///   comes to the top. A [measured](crate::VirtualList::measured) list keeps the row there while its rows
///   are measured.
///
/// Its `Debug` output shows no state.
#[derive(Clone, Copy)]
pub struct ScrollHandle {
    binding: Signal<Option<Rc<Control>>>,
}

impl ScrollHandle {
    /// A handle bound to nothing, owned by the current scope: its calls do nothing until a
    /// view binds it.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`signal`] does.
    #[must_use]
    pub fn new() -> Self {
        ScrollHandle {
            binding: signal(None),
        }
    }

    /// Jumps to `dp` from the start, as `offset.set(dp)` on the view's offset signal does:
    /// clamped to the range, stopping any motion (a jump at rest tells no phase). A value that
    /// is not finite is refused.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter), or inside another runtime
    /// than the one that made the handle.
    pub fn jump_to(&self, dp: f32) {
        if let Some(control) = self.control() {
            control.jump_to(dp);
        }
    }

    /// Springs the content to `dp` from the start, clamped to the range (see
    /// [`ScrollHandle`]). It replaces what moves the content: a drag ends (the finger's next
    /// moves move nothing, as after a jump), a fling or a bounce stops, and an animated scroll
    /// on its way starts again from rest towards the new target, as Compose's does. Before the
    /// first layout it jumps; to where the content rests already it does nothing. A value that
    /// is not finite is refused.
    ///
    /// # Panics
    ///
    /// As [`ScrollHandle::jump_to`].
    pub fn animate_to(&self, dp: f32) {
        if let Some(control) = self.control() {
            control.animate_to(dp);
        }
    }

    /// On a list, jumps so that row `index` (the last row when `index` is past the end) has its
    /// top at the top of the viewport, as near as the range allows; on a grid, the row that holds
    /// cell `index`. On a plain scroll view, and on a list or a grid with nothing in it, does
    /// nothing.
    ///
    /// # Panics
    ///
    /// As [`ScrollHandle::jump_to`].
    pub fn jump_to_row(&self, index: usize) {
        if let Some(control) = self.control()
            && let Some(top) = control.call_row(index)
        {
            control.jump_to_row(top);
        }
    }

    /// [`ScrollHandle::jump_to_row`] as an animated scroll ([`ScrollHandle::animate_to`]).
    ///
    /// # Panics
    ///
    /// As [`ScrollHandle::jump_to`].
    pub fn animate_to_row(&self, index: usize) {
        if let Some(control) = self.control()
            && let Some(top) = control.call_row(index)
        {
            control.animate_to_row(top);
        }
    }

    /// The view the handle is bound to, taken out of the binding so that no borrow is held
    /// while the call runs (it may call the app's listener). Read untracked: an effect that
    /// calls a handle does not rerun when the handle is bound again.
    fn control(&self) -> Option<Rc<Control>> {
        untrack(|| self.binding.try_with(Option::clone)).flatten()
    }

    /// Binds the handle to the view `control` reaches, replacing an earlier binding. When the
    /// scope current now goes (the view is rebuilt or removed), the handle forgets the view,
    /// unless another view bound it since, and moves the one bound before it again when that one
    /// is still there (a list's own row, once the pinned copy of it goes).
    pub(crate) fn bind(&self, control: Rc<Control>) {
        let binding = self.binding;
        let bound = Rc::downgrade(&control);
        let before = untrack(|| binding.try_with(Option::clone)).flatten();
        binding.try_set(Some(control));
        on_cleanup(move || {
            let still = untrack(|| {
                binding.try_with(|b| b.as_ref().is_some_and(|c| Rc::as_ptr(c) == bound.as_ptr()))
            });
            if still == Some(true) {
                binding.try_set(before.filter(|control| control.is_alive()));
            }
        });
    }
}

impl Default for ScrollHandle {
    /// [`ScrollHandle::new`].
    fn default() -> Self {
        ScrollHandle::new()
    }
}

impl fmt::Debug for ScrollHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScrollHandle").finish_non_exhaustive()
    }
}
