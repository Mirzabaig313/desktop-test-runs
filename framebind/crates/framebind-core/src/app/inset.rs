//! Keyboard focus in a scroller with bars floating over it
//! ([`BuildCx::bind_content_inset`](crate::BuildCx::bind_content_inset)): where Tab starts when
//! nothing has the focus.

use crate::accessibility;
use crate::element::{ElementId, Tree};
use crate::gesture::Axis;
use crate::paint::Hit;

use super::REVEAL_MARGIN_DP;

/// Whether revealing `e` would leave every scroller around it where it is, by the last paint: `e`
/// with its reveal margin is clear of the bar behind a move in direction `forward`, or the scroller
/// cannot go further back. True for an element that was not painted.
pub(super) fn clear_behind(tree: &Tree, hits: &[Hit], e: ElementId, forward: bool) -> bool {
    let Some(own) = last_hit(hits, e) else {
        return true;
    };
    let mut cur = tree.elements.get(e).and_then(|el| el.parent);
    // `Tree::set_children` refuses cycles. The bound is a second guard.
    for _ in 0..=tree.elements.len() {
        let Some((id, element)) = cur.and_then(|id| Some((id, tree.elements.get(id)?))) else {
            break;
        };
        if tree.content_inset(id) != (0.0, 0.0)
            && let Some(view) = last_hit(hits, id)
            && !clear_of_bar(tree, own, (id, view), forward)
        {
            return false;
        }
        cur = element.parent;
    }
    true
}

fn last_hit(hits: &[Hit], e: ElementId) -> Option<&Hit> {
    hits.iter().rev().find(|h| h.id == e)
}

/// [`clear_behind`] for one scroller, painted at `view`. True when its insets leave no room, since
/// the scroll view ignores such insets.
fn clear_of_bar(
    tree: &Tree,
    own: &Hit,
    (scroller, view): (ElementId, &Hit),
    forward: bool,
) -> bool {
    let Some(element) = tree.elements.get(scroller) else {
        return true;
    };
    let (lead, trail) = tree.content_inset(scroller);
    let horizontal = accessibility::scroll_axis(element) == Axis::Horizontal;
    let along = |h: &Hit| if horizontal { (h.x, h.w) } else { (h.y, h.h) };
    let ((at, len), (start, length)) = (along(own), along(view));
    // The insets and the margin are in the scroller's own dp.
    let (lead, trail, margin) = (
        lead * view.zoom,
        trail * view.zoom,
        REVEAL_MARGIN_DP * view.zoom,
    );
    if lead + trail >= length {
        return true;
    }
    // How far a reveal would move the page back, and how far the scroller can go that way. Half a
    // dp of slack for rounding.
    let (offset, max) = accessibility::scroll_position(element).unwrap_or((0.0, 0.0));
    let (lacks, room) = if forward {
        ((start + lead) - (at - margin), offset * view.zoom)
    } else {
        (
            (at + len + margin) - (start + length - trail),
            (max - offset) * view.zoom,
        )
    };
    lacks.min(room) <= 0.5
}
