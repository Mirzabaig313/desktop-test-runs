//! Which element an accessibility request reaches, and whether a service may focus it.

use super::App;
use crate::accessibility::{self, Part};
use crate::element::ElementId;

impl App {
    /// The element and part `req` aims at, or `None` when it is refused before its kind is
    /// looked at (see [`App::accessibility_action`]): another tree, a node not in the last
    /// tree, an element no longer shown, or a disabled one.
    pub(super) fn a11y_target(&self, req: &accesskit::ActionRequest) -> Option<(ElementId, Part)> {
        if req.target_tree != accesskit::TreeId::ROOT {
            return None;
        }
        let (e, part) = self.a11y_ids.built(req.target_node)?;
        if !accessibility::shown(&self.tree.borrow(), &self.hits, e) {
            return None;
        }
        // A disabled element offers nothing: neither its own node nor its extra actions'.
        if self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_some_and(accessibility::disabled)
        {
            return None;
        }
        Some((e, part))
    }

    /// Whether a service may click and focus `e` (see `accessibility::focusable`).
    pub(super) fn a11y_focusable(&self, e: ElementId) -> bool {
        let input_alive = self.input_of(e).is_some();
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .is_some_and(|el| accessibility::focusable(el, input_alive))
    }

    /// Whether a service may focus `e`: it is [focusable](accessibility::focusable) or
    /// [adjustable](accessibility::adjustable), or a scroller that is a focus stop of its own
    /// (see `accessibility::scroll_stops`).
    pub(super) fn a11y_takes_focus(&self, e: ElementId) -> bool {
        let adjustable = self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_some_and(accessibility::adjustable);
        if adjustable || self.a11y_focusable(e) {
            return true;
        }
        let tree = self.tree.borrow();
        let alive = |e| self.input_of(e).is_some();
        accessibility::scroll_stops(&tree, &self.hits, &alive).contains(&e)
    }
}
