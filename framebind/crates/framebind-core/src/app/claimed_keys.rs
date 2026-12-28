//! Keys a focused element claims ([`BuildCx::on_key`](crate::BuildCx::on_key)), and the arrows a
//! container takes from a focus move ([`BuildCx::on_arrow_key`](crate::BuildCx::on_arrow_key)).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::handlers::key_slot;
use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::text_input::{Key, KeyEvent};

impl App {
    /// Offers `e` to the key handlers from the focus up, nearest first, until one takes it. Flushes
    /// only when a handler ran.
    pub(super) fn claimed_key(&self, e: KeyEvent) -> Routed {
        let focus = self.env.focus;
        let Some(from) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        let Some(first) = self.next_claimant(from) else {
            return Routed::Unhandled;
        };
        // Read here: a borrow in the loop's head would last through the handler calls.
        let bound = self.tree.borrow().elements.len();
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let mut next = Some(first);
            // `Tree::set_children` refuses cycles. The bound is a second guard.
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

    /// The nearest element from `id` up, `id` included, that has a key handler and can take a key,
    /// with its parent.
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

    /// Calls `claimant`'s key handler while its enabled value reads true. Returns whether it took
    /// the key.
    fn offer_key(&self, claimant: ElementId, e: KeyEvent) -> bool {
        if !self.activation_open(claimant) {
            return false;
        }
        let mut taken = false;
        self.call_at(claimant, &|el| Some(key_slot(el)), |h| taken = h(e));
        taken
    }

    /// Offers an arrow about to move the focus to the container around the focus that asked for
    /// arrows. Returns whether it took the key.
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
    /// focus. `None` from inside a focus group below it, and while it cannot be reached.
    fn arrow_container(&self) -> Option<(ElementId, ElementId)> {
        let focus = self.env.focus;
        let mut child = self.rt.enter(|| focus.get_untracked())?;
        let tree = self.tree.borrow();
        // `Tree::set_children` refuses cycles. The bound is a second guard.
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
