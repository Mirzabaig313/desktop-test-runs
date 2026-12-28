//! The [modal](crate::Semantics::modal) element that keeps the focus and the accessibility tree
//! inside it.

use super::{left_out, shown_at};
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;

/// The [modal](crate::Semantics::modal) element that counts: the shown one that was painted last.
/// One that was taken out of the tree since the paint does not count.
pub(crate) fn modal_root(tree: &Tree, hits: &[Hit]) -> Option<ElementId> {
    hits.iter().rev().find_map(|hit| {
        let modal = tree.elements.get(hit.id).is_some_and(marked_modal);
        (modal && shown_in_tree(tree, hit.id) && shown_at(tree, Some(hit), hit.id, None))
            .then_some(hit.id)
    })
}

/// Walks the tree in paint order. A caller that walks often keeps it for its lists.
#[derive(Default)]
pub(crate) struct PaintOrder {
    /// The elements to visit. True for an on-top one whose turn has come.
    stack: Vec<(ElementId, bool)>,
    /// On-top elements, in the order met.
    put_off: Vec<ElementId>,
}

impl PaintOrder {
    /// Calls `visit` with each element [shown in the tree](shown_in_tree), in the order of
    /// `paint::paint`: depth first, with the [on-top](crate::BuildCx::set_on_top) elements after
    /// the rest.
    pub fn walk(&mut self, tree: &Tree, mut visit: impl FnMut(ElementId, &Element)) {
        let PaintOrder { stack, put_off } = self;
        stack.clear();
        put_off.clear();
        stack.extend(tree.root.map(|root| (root, false)));
        let mut next_put_off = 0;
        // An element is met at most twice. The bound guards against a cycle.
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
            if left_out(element) {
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

/// Like [`modal_root`], but from the tree as it is now. A dialog built since the last paint counts,
/// and so does one that the paint would cull. It allocates, so use it for events and not per frame.
pub(crate) fn modal_in_tree(tree: &Tree) -> Option<ElementId> {
    let mut last = None;
    PaintOrder::default().walk(tree, |id, element| {
        if marked_modal(element) {
            last = Some(id);
        }
    });
    last
}

/// Writes the text inputs that can be reached to `out`, in paint order: [shown in the
/// tree](shown_in_tree), and inside the modal element if there is one.
pub(crate) fn reachable_inputs(tree: &Tree, order: &mut PaintOrder, out: &mut Vec<ElementId>) {
    out.clear();
    let mut modal = None;
    order.walk(tree, |id, element| {
        if marked_modal(element) {
            modal = Some(id);
        }
        if element.rare.text_input.is_some() {
            out.push(id);
        }
    });
    if let Some(modal) = modal {
        out.retain(|&e| tree.within(e, modal));
    }
}

/// Whether `e` is attached to the root, and neither it nor an ancestor is hidden or faded out.
pub(crate) fn shown_in_tree(tree: &Tree, e: ElementId) -> bool {
    let Some(root) = tree.root else {
        return false;
    };
    let mut cur = Some(e);
    // The bound guards against a cycle, which `Tree::set_children` refuses.
    for _ in 0..=tree.elements.len() {
        let Some(element) = cur.and_then(|id| tree.elements.get(id)) else {
            return false;
        };
        if left_out(element) {
            return false;
        }
        if cur == Some(root) {
            return true;
        }
        cur = element.parent;
    }
    false
}

fn marked_modal(element: &Element) -> bool {
    element.semantics.as_ref().is_some_and(|s| s.modal)
}
