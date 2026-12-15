//! The hit path under a point and the painted origins input reads, for [`App`](super::App)'s
//! pointer routing.

#[cfg(test)]
use std::cell::Cell;

use framebind_text::hash::FxHashMap;

use crate::element::{ElementId, Tree};
use crate::paint::{Hit, Placement};
// Named only by the doc links.
#[cfg(doc)]
use crate::{gesture::participants, view::BuildCx};

/// The hit path under `(x, y)` (dp): the target, then its ancestors up to the root. The target
/// is the last painted element that contains the point and does not
/// [pass input through](BuildCx::bind_pass_through), unless a descendant's
/// [hit outset](BuildCx::bind_hit_outset) takes the point from it (`target_under` says when).
/// Empty when nothing painted is there. Hit boxes are clipped only by [clipping](crate::Visual::clip) ancestors, so a child drawn outside a
/// parent that does not clip is still hit; children are hit where their ancestors'
/// [transforms](BuildCx::bind_transform) drew them.
///
/// Every recognizer on the path joins the gesture arena ([`participants`]); the press goes to
/// the first element on it with a tap or press handler.
pub(super) fn hit_path(hits: &[Hit], tree: &Tree, x: f32, y: f32) -> Vec<ElementId> {
    let mut path = Vec::new();
    hit_path_into(hits, tree, x, y, &mut path);
    path
}

/// [`hit_path`] into `path`, emptied first, so a caller that keeps the list makes no new one per
/// event.
pub(super) fn hit_path_into(hits: &[Hit], tree: &Tree, x: f32, y: f32, path: &mut Vec<ElementId>) {
    path.clear();
    #[cfg(test)]
    let room = path.capacity();
    let Some(target) = target_under(hits, tree, x, y) else {
        return;
    };
    let mut cur = Some(target);
    while let Some(id) = cur {
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        if path.len() > tree.elements.len() {
            break;
        }
        let Some(element) = tree.elements.get(id) else {
            break;
        };
        path.push(id);
        cur = element.parent;
    }
    #[cfg(test)]
    KEPT_PATH_GROWTHS.with(|n| n.set(n.get() + usize::from(path.capacity() > room)));
}

/// The element a touch at `(x, y)` lands on, or `None` when nothing painted is there.
///
/// The topmost own box under the point (not a pass-through one) is the first candidate. A
/// box's [hit outset](BuildCx::bind_hit_outset) wins over it only when that box is an ancestor
/// of the outset's element, so a neighbour's own box and anything painted over the outset stay
/// ahead of it. The scan keeps no list: it reads the hits already walked.
fn target_under(hits: &[Hit], tree: &Tree, x: f32, y: f32) -> Option<ElementId> {
    // Pass-through is read now, not at paint, so a change applies before the next frame.
    let passes = |id| tree.elements.get(id).is_some_and(|e| e.pass_through);
    let mut reached = false;
    let mut found = None;
    for (at, hit) in hits.iter().enumerate().rev() {
        let inside = hit.contains(x, y);
        if !inside && !hit.reaches(x, y) {
            continue;
        }
        if passes(hit.id) {
            continue;
        }
        if inside {
            found = Some((at, hit.id));
            break;
        }
        reached = true;
    }
    let own = found.map(|(_, id)| id);
    if !reached {
        return own;
    }
    // Only elements painted after the own box can be inside it, and the scan above walked them.
    let after = found.map_or(0, |(at, _)| at + 1);
    nearest_outset(&hits[after..], tree, (x, y), own, &passes).or(own)
}

/// Among `hits` (painted after `own`), the element whose outset reaches `(x, y)`, which is a
/// descendant of `own` (any, when `own` is `None`), and whose box is the nearest to the point;
/// the later painted one on a tie. `passes` says which elements pass input through.
fn nearest_outset(
    hits: &[Hit],
    tree: &Tree,
    (x, y): (f32, f32),
    own: Option<ElementId>,
    passes: &impl Fn(ElementId) -> bool,
) -> Option<ElementId> {
    let mut best: Option<(f32, ElementId)> = None;
    for hit in hits {
        if !hit.reaches(x, y) || passes(hit.id) {
            continue;
        }
        let nearer = hit.distance_squared(x, y);
        if best.is_some_and(|(d, _)| d < nearer) || !below(tree, hit.id, own) {
            continue;
        }
        best = Some((nearer, hit.id));
    }
    best.map(|(_, id)| id)
}

/// Whether `id` is a descendant of `ancestor`; always true for no ancestor.
fn below(tree: &Tree, id: ElementId, ancestor: Option<ElementId>) -> bool {
    let Some(ancestor) = ancestor else {
        return true;
    };
    let mut cur = tree.elements.get(id).and_then(|e| e.parent);
    // `Tree::set_children` refuses cycles; the bound is a second guard.
    for _ in 0..tree.elements.len() {
        let Some(up) = cur else {
            return false;
        };
        if up == ancestor {
            return true;
        }
        cur = tree.elements.get(up).and_then(|e| e.parent);
    }
    false
}

#[cfg(test)]
thread_local! {
    /// Linear scans of the painted boxes for a placement, for the test that input never makes
    /// one per `Move`.
    pub(super) static PLACEMENT_SCANS: Cell<usize> = const { Cell::new(0) };
    /// Fills of a hit path list that had to grow it, for the test that scroll input keeps its
    /// list and so makes no heap operation for it once it has room.
    pub(super) static KEPT_PATH_GROWTHS: Cell<usize> = const { Cell::new(0) };
}

/// Where `e`'s border box was last painted, if it was: a linear scan, for the once-per-frame
/// callers. Input reads `App::placements` instead.
pub(super) fn painted_placement(hits: &[Hit], e: ElementId) -> Option<Placement> {
    #[cfg(test)]
    PLACEMENT_SCANS.with(|n| n.set(n.get() + 1));
    hits.iter().rev().find(|h| h.id == e).map(Hit::placement)
}

/// Where each element on `path` was painted (`painted` is `App::placements`, from the last
/// paint, where an element painted twice keeps its last box). Each is there: a painted
/// element's ancestors were painted before it.
pub(super) fn path_placements(
    painted: &FxHashMap<ElementId, Placement>,
    path: &[ElementId],
) -> FxHashMap<ElementId, Placement> {
    path.iter()
        .filter_map(|&id| painted.get(&id).map(|&p| (id, p)))
        .collect()
}

/// `at` (absolute dp) in the local dp of an element painted as `placement`. Every element of a
/// gesture was painted at its `Down` (it was hit), and one removed since is no longer a
/// participant (`forget_dead` drops removed participants before any action runs), so it always
/// has a placement; without one the handler is not called, rather than handed absolute
/// coordinates as if they were local.
pub(super) fn local(at: (f32, f32), placement: Option<Placement>) -> Option<(f32, f32)> {
    debug_assert!(
        placement.is_some(),
        "a gesture element with no painted placement"
    );
    Some(placement?.local(at))
}
