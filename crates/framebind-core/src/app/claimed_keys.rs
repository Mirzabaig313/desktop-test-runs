//! Keys a focused element claims ([`BuildCx::on_key`](crate::BuildCx::on_key)): the step of
//! [`App::key_event`] after the focused field's own keys and before the focus moves. And the
//! arrows a container takes at the focus move itself
//! ([`BuildCx::on_arrow_key`](crate::BuildCx::on_arrow_key)).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::handlers::key_slot;
use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::text_input::{Key, KeyEvent};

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

    /// Offers the arrow `key`, about to move the focus, to the container around it that asked for
    /// arrows; whether it took the key. Flushes only when a handler ran.
    pub(super) fn arrow_taken(&self, key: Key) -> bool {
        let Some((container, child)) = self.arrow_container() else {
            return false;
        };
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let mut taken = false;
            self.call_at(
                container,
                &|el| Some(&mut el.rare_keys.as_mut()?.arrow),
                |h| taken = h((key, child)),
            );
            taken
        }));
        self.flush_then_finish(ran)
    }

    /// The nearest element above the focus with an arrow handler, and its child that holds the
    /// focus. `None` with no such element, from inside a focus group below it, and while it is not
    /// shown or lies behind a modal element.
    fn arrow_container(&self) -> Option<(ElementId, ElementId)> {
        let focus = self.env.focus;
        let mut child = self.rt.enter(|| focus.get_untracked())?;
        let tree = self.tree.borrow();
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        for _ in 0..=tree.elements.len() {
            let element = tree.elements.get(child)?;
            if element.focus_group {
                return None;
            }
            let parent = element.parent?;
            let keys = tree.elements.get(parent)?.rare_keys.as_ref();
            if keys.is_some_and(|keys| keys.arrow.is_some()) {
                return accessibility::shown_or_new(&tree, &self.hits, parent)
                    .then_some((parent, child));
            }
            child = parent;
        }
        None
    }
}
