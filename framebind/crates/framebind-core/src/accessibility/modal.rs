//! Which [modal](crate::Semantics::modal) element holds the focus and the accessibility tree
//! inside it.

use super::{faded, shown_at};
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;

/// The [modal](crate::Semantics::modal) element that counts: the one painted last (in `hits`)
/// that is shown, leaving the modal test aside, and still in the tree (one taken out since the
/// paint, though alive, holds nothing back). `None` when no modal element is shown.
pub(crate) fn modal_root(tree: &Tree, hits: &[Hit]) -> Option<ElementId> {
    hits.iter().rev().find_map(|hit| {
        let modal = tree.elements.get(hit.id).is_some_and(marked_modal);
        (modal && shown_in_tree(tree, hit.id) && shown_at(tree, Some(hit), hit.id, None))
            .then_some(hit.id)
    })
}

/// The lists of a walk through the tree in paint order, kept by a caller that walks often.
#[derive(Default)]
pub(crate) struct PaintOrder {
    /// Each element to visit, and whether it is an on-top one taken up after the rest.
    stack: Vec<(ElementId, bool)>,
    /// The on-top elements met, in the order met.
    put_off: Vec<ElementId>,
}

impl PaintOrder {
    /// Calls `visit` with each element [shown in the tree](shown_in_tree), in paint order: depth
    /// first, each [on-top](crate::BuildCx::set_on_top) element and its subtree put off after the
    /// rest in the order met, as `paint::paint` walks. What is under a hidden or faded out element
    /// is not walked.
    pub fn walk(&mut self, tree: &Tree, mut visit: impl FnMut(ElementId, &Element)) {
        let PaintOrder { stack, put_off } = self;
        stack.clear();
        put_off.clear();
        stack.extend(tree.root.map(|root| (root, false)));
        let mut next_put_off = 0;
        // Each element is met at most twice (put off, then taken up); the bound guards cycles.
        for _ in 0..=2 * tree.elements.len() {
            let (id, lifted) = match stack.pop() {
                Some(step) => step,
                None => {
                    let Some(&id) = put_off.get(next_put_off) else {
                        break;
                    };
                    next_put_off += 1;
                    (id, true)
                }
            };
            let Some(element) = tree.elements.get(id) else {
                continue;
            };
            if element.semantics.as_ref().is_some_and(|s| s.hidden) || faded(element) {
                continue;
            }
            if element.on_top && !lifted {
                put_off.push(id);
                continue;
            }
            visit(id, element);
            stack.extend(element.children.iter().rev().map(|&c| (c, false)));
        }
    }
}

/// [`modal_root`] decided from the tree as it stands, with no paint: the last element in paint
/// order ([`PaintOrder::walk`]) that is marked modal and [shown in the tree](shown_in_tree). A
/// dialog built since the last paint counts; so does one the next paint would cull, which
/// `modal_root` leaves out. It allocates its walk's lists: for events, not frames.
pub(crate) fn modal_in_tree(tree: &Tree) -> Option<ElementId> {
    let mut last = None;
    PaintOrder::default().walk(tree, |id, element| {
        if marked_modal(element) {
            last = Some(id);
        }
    });
    last
}

/// Writes the text inputs that are [shown in the tree](shown_in_tree) and inside the modal
/// element that counts, if there is one (as [`modal_in_tree`] finds it), to `out`, in paint order.
/// One walk, which allocates nothing once `order` and `out` have room.
pub(crate) fn reachable_inputs(tree: &Tree, order: &mut PaintOrder, out: &mut Vec<ElementId>) {
    out.clear();
    let mut modal = None;
    order.walk(tree, |id, element| {
        if marked_modal(element) {
            modal = Some(id);
        }
        if element.text_input.is_some() {
            out.push(id);
        }
    });
    if let Some(modal) = modal {
        out.retain(|&e| tree.within(e, modal));
    }
}

/// Whether `e` is attached to the root with neither it nor an ancestor hidden or faded out:
/// what decides whether it shows, leaving aside where the paint put it.
pub(crate) fn shown_in_tree(tree: &Tree, e: ElementId) -> bool {
    let Some(root) = tree.root else {
        return false;
    };
    let mut cur = Some(e);
    // `Tree::set_children` refuses cycles; the bound is a second guard.
    for _ in 0..=tree.elements.len() {
        let Some(element) = cur.and_then(|id| tree.elements.get(id)) else {
            return false;
        };
        if element.semantics.as_ref().is_some_and(|s| s.hidden) || faded(element) {
            return false;
        }
        if cur == Some(root) {
            return true;
        }
        cur = element.parent;
    }
    false
}

/// Whether `element`'s semantics mark it [modal](crate::Semantics::modal).
fn marked_modal(element: &Element) -> bool {
    element.semantics.as_ref().is_some_and(|s| s.modal)
}
