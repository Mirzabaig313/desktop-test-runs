//! Scroll handles: a value with which the app scrolls a view later, such as for a "back to top"
//! button.

use std::fmt;
use std::rc::Rc;

use framebind_core::{Signal, on_cleanup, signal, untrack};

use super::view::Control;

/// Scrolls the view, list or grid it is bound to
/// ([`ScrollView::handle`](crate::ScrollView::handle),
/// [`VirtualList::handle`](crate::VirtualList::handle),
/// [`VirtualGrid::handle`](crate::VirtualGrid::handle)).
///
/// It is `Copy` and lives as long as the scope that made it. The calls take effect at once. A
/// handle that is bound to nothing does nothing, and one that is bound twice moves the view bound
/// last.
///
/// The animated calls jump instead with [`Env::reduce_motion`](framebind_core::Env::reduce_motion).
/// Any other scroll stops them, as it stops a fling.
#[derive(Clone, Copy)]
pub struct ScrollHandle {
    binding: Signal<Option<Rc<Control>>>,
}

impl ScrollHandle {
    /// A handle that is bound to nothing yet, owned by the current scope.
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

    /// Jumps to `dp` from the start, clamped to the range, and stops any motion. A value that is
    /// not finite is ignored.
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

    /// Springs the content to `dp` from the start, clamped to the range, in place of any other
    /// motion. A target more than three viewports away is first approached by a jump, so a long
    /// list does not build every row on the way. A value that is not finite is ignored.
    ///
    /// # Panics
    ///
    /// As [`ScrollHandle::jump_to`].
    pub fn animate_to(&self, dp: f32) {
        if let Some(control) = self.control() {
            control.animate_to(dp);
        }
    }

    /// Brings row `index` of a list to the top of the viewport, or as near as the range allows. An
    /// index past the end is the last row. On a grid it is the row that holds cell `index`. Does
    /// nothing on a plain scroll view.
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

    /// [`ScrollHandle::jump_to_row`] with the motion of [`ScrollHandle::animate_to`].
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

    /// The bound view, cloned so that no borrow is held while the call runs the app's listener.
    /// Untracked.
    fn control(&self) -> Option<Rc<Control>> {
        untrack(|| self.binding.try_with(Option::clone)).flatten()
    }

    /// Binds the handle to a view until the current scope goes. Then it returns to the view that
    /// was bound before, if that is still there: a list's own row, once the pinned copy of it goes.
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
