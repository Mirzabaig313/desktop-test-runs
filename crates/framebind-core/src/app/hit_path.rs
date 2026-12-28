//! The hit path under a point, and where elements were painted.

#[cfg(test)]
use std::cell::Cell;

use framebind_text::hash::FxHashMap;

use crate::element::{ElementId, Tree};
use crate::paint::{Hit, Placement};
#[cfg(doc)]
use crate::{gesture::participants, view::BuildCx};

/// The hit path under `(x, y)` in dp: the target, then its ancestors up to the root. Empty when
/// nothing painted is there.
///
/// Only [clipping](crate::Visual::clip) ancestors cut a hit box, so a child drawn outside its
/// parent is still hit. Every recognizer on the path joins the gesture arena ([`participants`]).
pub(super) fn hit_path(hits: &[Hit], tree: &Tree, x: f32, y: f32) -> Vec<ElementId> {
    let mut path = Vec::new();
    hit_path_into(hits, tree, x, y, &mut path);
    path
}

/// [`hit_path`] into `path`, so that a caller can reuse the list.
pub(super) fn hit_path_into(hits: &[Hit], tree: &Tree, x: f32, y: f32, path: &mut Vec<ElementId>) {
    path.clear();
    #[cfg(test)]
    let room = path.capacity();
    let Some(target) = target_under(hits, tree, x, y) else {
        return;
    };
    let mut cur = Some(target);
    while let Some(id) = cur {
        // `Tree::set_children` refuses cycles. The bound is a second guard.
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

/// The element a touch at `(x, y)` lands on: the topmost box that contains the point and does not
/// [pass input through](BuildCx::bind_pass_through).
///
/// A [hit outset](BuildCx::bind_hit_outset) wins over that box only if its element is a descendant
/// of the box, so a neighbour's own box and anything painted over the outset stay ahead of it.
fn target_under(hits: &[Hit], tree: &Tree, x: f32, y: f32) -> Option<ElementId> {
    // Read now and not at paint, so a change applies before the next frame.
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
    // Only elements painted after the own box can be inside it.
    let after = found.map_or(0, |(at, _)| at + 1);
    nearest_outset(&hits[after..], tree, (x, y), own, &passes).or(own)
}

/// The descendant of `own` (or any element for `None`) whose outset reaches `(x, y)` and whose box
/// is nearest to the point. The later painted one wins a tie.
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

/// Whether `id` is a descendant of `ancestor`. True for no ancestor.
fn below(tree: &Tree, id: ElementId, ancestor: Option<ElementId>) -> bool {
    let Some(ancestor) = ancestor else {
        return true;
    };
    let mut cur = tree.elements.get(id).and_then(|e| e.parent);
    // `Tree::set_children` refuses cycles. The bound is a second guard.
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
    /// Linear scans of the painted boxes for a placement.
    pub(super) static PLACEMENT_SCANS: Cell<usize> = const { Cell::new(0) };
    /// Fills of a hit path list that had to grow it.
    pub(super) static KEPT_PATH_GROWTHS: Cell<usize> = const { Cell::new(0) };
}

/// Where `e`'s border box was last painted. A linear scan, for callers that run once per frame.
/// Input reads `App::placements`.
pub(super) fn painted_placement(hits: &[Hit], e: ElementId) -> Option<Placement> {
    #[cfg(test)]
    PLACEMENT_SCANS.with(|n| n.set(n.get() + 1));
    hits.iter().rev().find(|h| h.id == e).map(Hit::placement)
}

/// Where each element on `path` was last painted.
pub(super) fn path_placements(
    painted: &FxHashMap<ElementId, Placement>,
    path: &[ElementId],
) -> FxHashMap<ElementId, Placement> {
    path.iter()
        .filter_map(|&id| painted.get(&id).map(|&p| (id, p)))
        .collect()
}

/// `at` (absolute dp) in the local dp of an element painted as `placement`. Every element of a
/// gesture was hit, so it has a placement. Without one the handler is not called, since absolute
/// coordinates would be wrong.
pub(super) fn local(at: (f32, f32), placement: Option<Placement>) -> Option<(f32, f32)> {
    debug_assert!(
        placement.is_some(),
        "a gesture element with no painted placement"
    );
    Some(placement?.local(at))
}
