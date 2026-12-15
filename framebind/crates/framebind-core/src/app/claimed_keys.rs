//! Keys a focused element claims ([`BuildCx::on_key`](crate::BuildCx::on_key)): the step of
//! [`App::key_event`] after the focused field's own keys and before the focus moves.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::handlers::key_slot;
use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::text_input::KeyEvent;

impl App {
    /// Offers `e` to the key handlers from the focus up, the nearest first, until one takes it
    /// (`Moved`, so key mode switches on). Unhandled when nothing is focused or no handler
    /// takes it. Allocates nothing: one handler is found at a time under a short borrow, and
    /// called with none held. Flushes only when a handler ran, so a key nothing claims costs
    /// what it cost before.
    pub(super) fn claimed_key(&self, e: KeyEvent) -> Routed {
        let focus = self.env.focus;
        let Some(from) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        let Some(first) = self.next_claimant(from) else {
            return Routed::Unhandled;
        };
        // Read first: a borrow in the loop's head would last through the handler calls.
        let bound = self.tree.borrow().elements.len();
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let mut next = Some(first);
            // `Tree::set_children` refuses cycles; the bound is a second guard.
            for _ in 0..=bound {
                let Some((claimant, parent)) = next else {
                    return false;
                };
                if self.offer_key(claimant, e) {
                    return true;
                }
                // Read after the call: the handler may have moved or removed elements.
                let up = self
                    .tree
                    .borrow()
                    .elements
                    .get(claimant)
                    .map_or(parent, |el| el.parent);
                next = up.and_then(|id| self.next_claimant(id));
            }
            false
        }));
        Routed::moved(self.flush_then_finish(ran))
    }

    /// The nearest element from `id` up (`id` itself first) that has a key handler and is
    /// shown, not behind a shown modal element and not disabled, with its parent as it was
    /// read. `None` when there is none.
    fn next_claimant(&self, id: ElementId) -> Option<(ElementId, Option<ElementId>)> {
        let tree = self.tree.borrow();
        let mut cur = Some(id);
        for _ in 0..=tree.elements.len() {
            let here = cur?;
            let el = tree.elements.get(here)?;
            if el.on_key.is_some()
                && !accessibility::disabled(el)
                && accessibility::shown_or_new(&tree, &self.hits, here)
            {
                return Some((here, el.parent));
            }
            cur = el.parent;
        }
        None
    }

    /// Calls `claimant`'s key handler with `e` while its enabled value reads true (read with
    /// no borrow held: a memo may run app code). True when the handler took the key.
    fn offer_key(&self, claimant: ElementId, e: KeyEvent) -> bool {
        if !self.activation_open(claimant) {
            return false;
        }
        let mut taken = false;
        self.call_at(claimant, &|el| Some(key_slot(el)), |h| taken = h(e));
        taken
    }
}
