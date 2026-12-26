//! The keyboard's view of a scroller with bars floating over it
//! ([`BuildCx::bind_content_inset`](crate::BuildCx::bind_content_inset)): where Tab starts when
//! nothing has the focus.

use crate::accessibility;
use crate::element::{ElementId, Tree};
use crate::gesture::Axis;
use crate::paint::Hit;

use super::REVEAL_MARGIN_DP;

/// Whether `e`'s painted box, with the room a reveal keeps around it, is clear of the bar behind
/// a move over every scroller around it, so its reveal moves nothing back: for each, going on
/// (`forward`), its start lies at or past the start inset's edge, or the scroller is at its
/// start; going back, its end lies at or before the end inset's edge, or the scroller is at its
/// end. By the last paint. True for an element in no scroller with an inset, and for one that
/// was not painted.
pub(super) fn clear_behind(tree: &Tree, hits: &[Hit], e: ElementId, forward: bool) -> bool {
    let Some(own) = last_hit(hits, e) else {
        return true;
    };
    let mut cur = tree.elements.get(e).and_then(|el| el.parent);
    // `Tree::set_children` refuses cycles; the bound is a second guard.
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

/// Where `e` was painted last.
fn last_hit(hits: &[Hit], e: ElementId) -> Option<&Hit> {
    hits.iter().rev().find(|h| h.id == e)
}

/// [`clear_behind`] for one scroller, painted at `view`. True when its insets leave no room (the
/// scroll view ignores those).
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
    // The insets and the margin are in the scroller's own dp; its hit is drawn `zoom` times
    // larger.
    let (lead, trail, margin) = (
        lead * view.zoom,
        trail * view.zoom,
        REVEAL_MARGIN_DP * view.zoom,
    );
    if lead + trail >= length {
        return true;
    }
    // How far a reveal of `e` would move back over the page: what its margin lacks, as far as
    // the scroller can go that way. Half a dp of slack for the rounding of the boxes.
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
