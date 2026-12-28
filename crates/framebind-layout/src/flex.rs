//! Flex layout after section 9 of the CSS Flexible Box Layout Level 1 specification.
//!
//! Sizes are border-box. Inputs are sanitised first, so frames are finite and never negative in
//! size. An `Auto` minimum size is 0, not min-content.
//!
//! The size of a wrapping row depends on the width it is given, like that of a text leaf. Both go
//! through the cached [`intrinsic`] query.

use crate::style::{
    Align, Dimension, Direction, Edges, FlexWrap, Justify, LayoutFrame, LayoutStyle, Offsets,
    Position,
};
use crate::tree::{LayoutTree, Measure, NodeId, SizeKey};

/// Largest size or offset, in dp: 2^23. Above it the spacing between `f32` values exceeds 1 dp.
pub const MAX_DP: f32 = 8_388_608.0;
const NONE_BITS: u32 = u32::MAX;
/// Layout recurses once per level. Deeper nodes get a zero size, which keeps a view that contains
/// itself from overflowing the stack.
pub(crate) const MAX_DEPTH: usize = 256;
/// Most passes of the freeze loop in [`resolve_lengths`]. Real rows settle in two or three. The cap
/// keeps a hostile row from taking one pass per item.
pub(crate) const MAX_FLEX_PASSES: usize = 32;
/// Most sizes a node caches, one per distinct query. The oldest is dropped first.
pub(crate) const MAX_CACHED_SIZES: usize = 16;

type O2 = (Option<f32>, Option<f32>);

fn fin(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_DP)
    } else {
        0.0
    }
}

fn fin_dim(d: Dimension) -> Dimension {
    match d {
        Dimension::Auto => Dimension::Auto,
        Dimension::Dp(v) => Dimension::Dp(fin(v)),
        Dimension::Percent(p) => Dimension::Percent(fin(p).min(100.0)),
    }
}

fn fin_edges(e: Edges) -> Edges {
    Edges {
        top: fin(e.top),
        end: fin(e.end),
        bottom: fin(e.bottom),
        start: fin(e.start),
    }
}

pub(crate) fn sanitize_style(s: LayoutStyle) -> LayoutStyle {
    LayoutStyle {
        gap: fin(s.gap),
        padding: fin_edges(s.padding),
        margin: fin_edges(s.margin),
        width: fin_dim(s.width),
        height: fin_dim(s.height),
        min_width: fin_dim(s.min_width),
        min_height: fin_dim(s.min_height),
        max_width: fin_dim(s.max_width),
        max_height: fin_dim(s.max_height),
        grow: fin(s.grow),
        shrink: fin(s.shrink),
        basis: fin_dim(s.basis),
        inset: Offsets {
            top: s.inset.top.map(fin),
            end: s.inset.end.map(fin),
            bottom: s.inset.bottom.map(fin),
            start: s.inset.start.map(fin),
        },
        aspect_ratio: s.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0),
        ..s
    }
}

/// `None` for `Auto` and for percentages of an unknown size.
fn resolve(d: Dimension, base: Option<f32>) -> Option<f32> {
    match d {
        Dimension::Auto => None,
        Dimension::Dp(v) => Some(fin(v)),
        Dimension::Percent(p) => base.map(|b| fin(fin(b) * fin(p).min(100.0) / 100.0)),
    }
}

/// Min wins over a smaller max.
fn clamp(v: f32, min: f32, max: f32) -> f32 {
    fin(v.min(max).max(min))
}

/// With an aspect ratio and one definite side, gives the other side within its limits.
fn by_ratio(ratio: Option<f32>, lim: &Limits, (dw, dh): O2) -> O2 {
    match (ratio, dw, dh) {
        (Some(r), Some(w), None) => (Some(w), Some(clamp(w / r, lim.min_h, lim.max_h))),
        (Some(r), None, Some(h)) => (Some(clamp(h * r, lim.min_w, lim.max_w)), Some(h)),
        _ => (dw, dh),
    }
}

/// Whether a container styled `s` stretches its child styled `cs`: the child is aligned `Stretch`
/// and has no definite cross size against the percentage base `pct_cross`.
fn stretched(s: &LayoutStyle, cs: &LayoutStyle, pct_cross: Option<f32>) -> bool {
    let align = cs.align_self.unwrap_or(s.align_items);
    let cross_dim = if s.direction == Direction::Row {
        cs.height
    } else {
        cs.width
    };
    align == Align::Stretch && resolve(cross_dim, pct_cross).is_none()
}

/// The cross size a stretched child takes while its main size is found, or `None` when its main
/// size does not depend on it. `limit` is the cross space offered, less the child's margins.
///
/// It matters to a child with an aspect ratio, and to one that holds such a box (`holds`, see
/// [`holds_ratio`]): measured at another cross size than it is laid out at, it would get the wrong
/// main size.
fn ratio_cross(
    s: &LayoutStyle,
    cs: &LayoutStyle,
    pct: O2,
    limit: Option<f32>,
    holds: bool,
) -> Option<f32> {
    let row = s.direction == Direction::Row;
    let (_, pct_cross) = swap(row, pct.0, pct.1);
    let decides = cs.aspect_ratio.is_some() || holds;
    let limit = limit.filter(|_| decides && stretched(s, cs, pct_cross))?;
    let (min, max) = Limits::of(cs, pct).axis(row, false);
    Some(clamp(limit, min, max))
}

/// Whether `id` has an in-flow descendant with an aspect ratio, at any depth.
fn holds_ratio(t: &mut LayoutTree, id: NodeId) -> bool {
    holds_ratio_within(t, id, MAX_DEPTH).0
}

/// [`holds_ratio`] for at most `levels` levels, and whether that bound cut the search. An answer
/// that was not cut is cached on the node.
fn holds_ratio_within(t: &mut LayoutTree, id: NodeId, levels: usize) -> (bool, bool) {
    let Some(node) = t.node(id) else {
        return (false, false);
    };
    if let Some(known) = node.holds_ratio {
        return (known, false);
    }
    let count = node.children.len();
    let (mut found, mut cut) = (false, false);
    for i in 0..count {
        let Some(&c) = t.node(id).and_then(|n| n.children.get(i)) else {
            break;
        };
        let cs = style_of(t, c);
        if cs.position != Position::Relative {
            continue;
        }
        if cs.aspect_ratio.is_some() {
            found = true;
            break;
        }
        if levels <= 1 {
            cut |= t.node(c).is_some_and(|n| !n.children.is_empty());
            continue;
        }
        let (below, below_cut) = holds_ratio_within(t, c, levels - 1);
        cut |= below_cut;
        if below {
            found = true;
            break;
        }
    }
    if (found || !cut)
        && let Some(node) = t.node_mut(id)
    {
        node.holds_ratio = Some(found);
    }
    (found, cut && !found)
}

fn swap<T>(row: bool, a: T, b: T) -> (T, T) {
    if row { (a, b) } else { (b, a) }
}

fn bits(v: Option<f32>) -> u32 {
    v.map_or(NONE_BITS, f32::to_bits)
}

fn pad_sum(s: &LayoutStyle) -> (f32, f32) {
    (
        s.padding.start + s.padding.end,
        s.padding.top + s.padding.bottom,
    )
}

fn margin_sum(e: &Edges) -> (f32, f32) {
    (e.start + e.end, e.top + e.bottom)
}

/// The margins of a child on the main and the cross axis.
fn axis_margins(row: bool, cs: &LayoutStyle) -> (f32, f32) {
    let (h, v) = margin_sum(&cs.margin);
    swap(row, h, v)
}

/// Box limits, with percentages resolved.
struct Limits {
    min_w: f32,
    max_w: f32,
    min_h: f32,
    max_h: f32,
}

impl Limits {
    fn of(s: &LayoutStyle, pct: O2) -> Self {
        Limits {
            min_w: resolve(s.min_width, pct.0)
                .unwrap_or(0.0)
                .max(s.padding.start + s.padding.end),
            max_w: resolve(s.max_width, pct.0).unwrap_or(MAX_DP),
            min_h: resolve(s.min_height, pct.1)
                .unwrap_or(0.0)
                .max(s.padding.top + s.padding.bottom),
            max_h: resolve(s.max_height, pct.1).unwrap_or(MAX_DP),
        }
    }

    /// `(min, max)` on the main or the cross axis.
    fn axis(&self, row: bool, main: bool) -> (f32, f32) {
        let width = row == main;
        if width {
            (self.min_w, self.max_w)
        } else {
            (self.min_h, self.max_h)
        }
    }
}

/// The state of one layout pass.
struct Pass<'a> {
    m: &'a mut dyn Measure,
    /// The deepest level reached since [`enter`], past [`MAX_DEPTH`] when nodes were left out.
    reach: usize,
    /// Nodes at [`MAX_DEPTH`] whose children were left out.
    cut_at: Vec<NodeId>,
}

/// Whether the children of a node at `depth` are past [`MAX_DEPTH`]. Records the cut.
fn cut_below(cx: &mut Pass<'_>, depth: usize) -> bool {
    let cut = depth >= MAX_DEPTH;
    if cut {
        cx.reach = cx.reach.max(depth + 1);
    }
    cut
}

/// Drops the caches of `id` if they do not hold at `depth`. Moving a subtree does not dirty it, but
/// sizes computed at another depth are only valid if the depth cap cut the subtree at neither.
fn fit_caches(t: &mut LayoutTree, id: NodeId, depth: usize) {
    let Some(node) = t.node_mut(id) else { return };
    let (was, reach) = (node.cache_depth, node.reach);
    if was != depth && (was + reach > MAX_DEPTH || depth + reach > MAX_DEPTH) {
        node.sizes.clear();
        node.laid_out = None;
        node.reach = 0;
    }
    node.cache_depth = depth;
}

/// Starts computing a node at `depth`. Returns the outer reach for [`leave`].
fn enter(cx: &mut Pass<'_>, depth: usize) -> usize {
    std::mem::replace(&mut cx.reach, depth)
}

/// Ends computing `id`: records how far down it reached and passes that up.
fn leave(t: &mut LayoutTree, id: NodeId, cx: &mut Pass<'_>, depth: usize, outer: usize) {
    if let Some(node) = t.node_mut(id) {
        node.reach = node.reach.max(cx.reach - depth);
    }
    cx.reach = cx.reach.max(outer);
}

/// Counts the reach of a cached result of `id` as reached.
fn reuse(t: &LayoutTree, id: NodeId, cx: &mut Pass<'_>, depth: usize) {
    if let Some(node) = t.node(id) {
        cx.reach = cx.reach.max(depth + node.reach);
    }
}

fn style_of(t: &LayoutTree, id: NodeId) -> LayoutStyle {
    t.node(id).map(|n| n.style).unwrap_or_default()
}

/// Final border-box size of a child at `depth`. `pct` is the parent's definite content size,
/// `avail` the space the child may take, `forced` a size already decided by flex or stretch.
fn child_size(
    t: &mut LayoutTree,
    id: NodeId,
    pct: O2,
    avail: O2,
    forced: O2,
    cx: &mut Pass<'_>,
    depth: usize,
) -> (f32, f32) {
    let s = style_of(t, id);
    let lim = Limits::of(&s, pct);
    let dw = forced
        .0
        .or_else(|| resolve(s.width, pct.0))
        .map(|v| clamp(v, lim.min_w, lim.max_w));
    let dh = forced
        .1
        .or_else(|| resolve(s.height, pct.1))
        .map(|v| clamp(v, lim.min_h, lim.max_h));
    let (dw, dh) = by_ratio(s.aspect_ratio, &lim, (dw, dh));
    if let (Some(w), Some(h)) = (dw, dh) {
        return (w, h);
    }
    let aw = dw.or(avail.0.map(|a| fin(a).min(lim.max_w)));
    let ah = dh.or(avail.1.map(|a| fin(a).min(lim.max_h)));
    let (iw, ih) = intrinsic(t, id, (aw, ah), (dw, dh), cx, depth);
    let measured_w = iw;
    let iw = avail.0.map_or(iw, |a| iw.min(fin(a)));
    let ih = avail.1.map_or(ih, |a| ih.min(fin(a)));
    let w = dw.unwrap_or_else(|| clamp(iw, lim.min_w, lim.max_w));
    if let Some(r) = s.aspect_ratio {
        // Neither side was definite, so the content gave the width.
        return (w, clamp(w / r, lim.min_h, lim.max_h));
    }
    if wraps(&s) && dw.is_none() && dh.is_none() && w != measured_w {
        // The lines were broken at the measured width. Measure the height again at the final one.
        let (_, ih) = intrinsic(t, id, (Some(w), ah), (Some(w), None), cx, depth);
        let ih = avail.1.map_or(ih, |a| ih.min(fin(a)));
        return (w, clamp(ih, lim.min_h, lim.max_h));
    }
    (w, dh.unwrap_or_else(|| clamp(ih, lim.min_h, lim.max_h)))
}

/// Border-box size from the content, for the available space `avail` and the definite sizes `def`.
/// Cached until the node or a descendant is dirtied.
fn intrinsic(
    t: &mut LayoutTree,
    id: NodeId,
    avail: O2,
    def: O2,
    cx: &mut Pass<'_>,
    depth: usize,
) -> (f32, f32) {
    let key: SizeKey = [bits(avail.0), bits(avail.1), bits(def.0), bits(def.1)];
    fit_caches(t, id, depth);
    if let Some(node) = t.node(id)
        && let Some(&(_, v)) = node.sizes.iter().find(|(k, _)| *k == key)
    {
        reuse(t, id, cx, depth);
        return v;
    }
    let outer = enter(cx, depth);
    let v = intrinsic_uncached(t, id, avail, def, cx, depth);
    leave(t, id, cx, depth, outer);
    if let Some(node) = t.node_mut(id) {
        if node.sizes.len() >= MAX_CACHED_SIZES {
            node.sizes.remove(0);
        }
        node.sizes.push((key, v));
    }
    v
}

fn intrinsic_uncached(
    t: &mut LayoutTree,
    id: NodeId,
    avail: O2,
    def: O2,
    cx: &mut Pass<'_>,
    depth: usize,
) -> (f32, f32) {
    let Some(node) = t.node(id) else {
        return (0.0, 0.0);
    };
    let s = node.style;
    let measured = node.measured_leaf;
    let (ph, pv) = pad_sum(&s);
    let sub = |v: Option<f32>, p: f32| v.map(|v| (v - p).max(0.0));
    let content_avail = (sub(avail.0, ph), sub(avail.1, pv));
    if measured {
        let (w, h) = cx.m.measure(id, content_avail.0, content_avail.1);
        return (fin(w) + ph, fin(h) + pv);
    }
    let has_flow = t.node(id).is_some_and(|n| {
        n.children
            .iter()
            .any(|c| style_of(t, *c).position == Position::Relative)
    });
    if !has_flow || cut_below(cx, depth) {
        return (ph, pv);
    }
    let row = s.direction == Direction::Row;
    let content_def = (sub(def.0, ph), sub(def.1, pv));
    let (main_def, cross_def) = swap(row, content_def.0, content_def.1);
    let (_, avail_cross) = swap(row, content_avail.0, content_avail.1);
    let cross_limit = cross_def.or(avail_cross);
    let (items, main, pct, wrapped) = if wraps(&s) {
        measure_wrapping(t, id, &s, content_def, content_avail, cx, depth)
    } else {
        let (items, main) = flow(
            t,
            id,
            content_def,
            content_avail,
            (main_def, false),
            cx,
            depth,
        );
        (items, main, content_def, false)
    };
    // The cross size of an item at its resolved main size, with margins.
    let outer_cross = |t: &mut LayoutTree, it: &Item, cx: &mut Pass<'_>| {
        let cs = style_of(t, it.id);
        let (_, cm_cross) = axis_margins(row, &cs);
        let limit = cross_limit.map(|c| (c - cm_cross).max(0.0));
        let (fw, fh) = swap(row, Some(it.target), None);
        let (aw, ah) = swap(row, None, limit);
        let (w, h) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
        swap(row, h, w).0 + cm_cross
    };
    let mut cross: f32 = 0.0;
    if wrapped {
        let mut start = 0;
        while start < items.len() {
            let end = line_end(t, &items, start, main, s.gap);
            let mut tallest: f32 = 0.0;
            for it in &items[start..end] {
                tallest = tallest.max(outer_cross(t, it, cx));
            }
            if start > 0 {
                cross += s.gap;
            }
            cross += tallest;
            start = end;
        }
    } else {
        for it in &items {
            cross = cross.max(outer_cross(t, it, cx));
        }
    }
    let (w, h) = swap(row, main, cross);
    (fin(w) + ph, fin(h) + pv)
}

/// Measures the flow of the wrapping row `id`. Returns its items, its content width, the percentage
/// base, and whether to break it into lines. `false` means measured as without wrap.
///
/// A row without a definite width may be laid out at its content width or, when stretched, at the
/// width offered. If its children fit on one line at both, it is measured as without wrap.
/// Otherwise it fills the width offered and breaks its lines there, as its layout will.
fn measure_wrapping(
    t: &mut LayoutTree,
    id: NodeId,
    s: &LayoutStyle,
    content_def: O2,
    content_avail: O2,
    cx: &mut Pass<'_>,
    depth: usize,
) -> (Vec<Item>, f32, O2, bool) {
    let offered = content_def.0.or(content_avail.0);
    if content_def.0.is_none() {
        let (items, m) = flow(t, id, content_def, content_avail, (None, false), cx, depth);
        let fits_at = |t: &mut LayoutTree, w: f32, cx: &mut Pass<'_>| {
            let pct = (Some(w), content_def.1);
            let (items, _) = flow(t, id, pct, content_avail, (Some(w), true), cx, depth);
            items.is_empty() || line_end(t, &items, 0, w, s.gap) == items.len()
        };
        if fits_at(t, m, cx) && offered.is_none_or(|a| fits_at(t, a, cx)) {
            return (items, m, content_def, false);
        }
    }
    let pct = (offered, content_def.1);
    let (items, main) = flow(t, id, pct, content_avail, (offered, true), cx, depth);
    (items, main, pct, true)
}

pub(crate) struct Item {
    id: NodeId,
    /// Margins on the main axis.
    margin: f32,
    base: f32,
    hyp: f32,
    min: f32,
    max: f32,
    grow: f32,
    shrink: f32,
    target: f32,
    /// The clamped size minus the unclamped one in the last pass (CSS Flexbox 9.7 step 4d).
    violation: f32,
    frozen: bool,
}

/// Resolves the main sizes of the in-flow children of `id`. Returns them with the content main
/// size.
///
/// `pct` is the percentage base, `avail` the available content size and `main_def` the definite
/// content main size. Without the last, the main size is the sum of the hypothetical sizes, at most
/// the space available. With `wrap` each line resolves its lengths on its own.
fn flow(
    t: &mut LayoutTree,
    id: NodeId,
    pct: O2,
    avail: O2,
    (main_def, wrap): (Option<f32>, bool),
    cx: &mut Pass<'_>,
    depth: usize,
) -> (Vec<Item>, f32) {
    let s = style_of(t, id);
    let row = s.direction == Direction::Row;
    let (avail_main, avail_cross) = swap(row, avail.0, avail.1);
    let kids: Vec<NodeId> = t.node(id).map(|n| n.children.clone()).unwrap_or_default();
    let mut items = Vec::new();
    for kid in kids {
        let cs = style_of(t, kid);
        if cs.position != Position::Relative {
            continue;
        }
        let (mm, cm) = axis_margins(row, &cs);
        let (min, max) = Limits::of(&cs, pct).axis(row, true);
        let (pct_main, _) = swap(row, pct.0, pct.1);
        let main_dim = if row { cs.width } else { cs.height };
        let basis = if cs.basis == Dimension::Auto {
            main_dim
        } else {
            cs.basis
        };
        let base = match resolve(basis, pct_main) {
            Some(v) => v,
            None => {
                let limit = avail_cross.map(|a| (a - cm).max(0.0));
                let (aw, ah) = swap(row, None, limit);
                // Checked first, to walk the subtree only when `ratio_cross` uses the answer.
                let (_, pct_cross) = swap(row, pct.0, pct.1);
                let holds = cs.aspect_ratio.is_none()
                    && limit.is_some()
                    && stretched(&s, &cs, pct_cross)
                    && holds_ratio(t, kid);
                let (fw, fh) = swap(row, None, ratio_cross(&s, &cs, pct, limit, holds));
                let (w, h) = child_size(t, kid, pct, (aw, ah), (fw, fh), cx, depth + 1);
                swap(row, w, h).0
            }
        };
        items.push(Item {
            id: kid,
            margin: mm,
            base,
            hyp: clamp(base, min, max),
            min,
            max,
            grow: cs.grow,
            shrink: cs.shrink,
            target: 0.0,
            violation: 0.0,
            frozen: false,
        });
    }
    let gaps = s.gap * items.len().saturating_sub(1) as f32;
    let hyp_sum: f32 = items.iter().map(|i| i.hyp + i.margin).sum::<f32>() + gaps;
    let main = fin(main_def.unwrap_or_else(|| avail_main.map_or(hyp_sum, |a| hyp_sum.min(fin(a)))));
    if wrap {
        let mut start = 0;
        while start < items.len() {
            let end = line_end(t, &items, start, main, s.gap);
            let line_gaps = s.gap * (end - start - 1) as f32;
            resolve_lengths(
                &mut items[start..end],
                (main - line_gaps).max(0.0),
                MAX_FLEX_PASSES,
            );
            start = end;
        }
    } else {
        resolve_lengths(&mut items, (main - gaps).max(0.0), MAX_FLEX_PASSES);
    }
    (items, main)
}

fn wraps(s: &LayoutStyle) -> bool {
    s.wrap == FlexWrap::Wrap && s.direction == Direction::Row
}

/// The end (exclusive) of the line that starts at `items[start]`: items are taken while their outer
/// hypothetical sizes fit `main`, and always at least one.
///
/// A size converted from content to border box and back can lose an ulp. The slack in `limit` keeps
/// items that fit exactly from wrapping because of it.
#[cfg_attr(
    not(test),
    expect(
        unused_variables,
        reason = "`t` counts the items looked at in tests only"
    )
)]
fn line_end(t: &mut LayoutTree, items: &[Item], start: usize, main: f32, gap: f32) -> usize {
    let limit = main + (main * 1e-6).max(0.01);
    let mut used = items[start].hyp + items[start].margin;
    let mut end = start + 1;
    while let Some(it) = items.get(end) {
        #[cfg(test)]
        {
            t.line_steps += 1;
        }
        let next = used + gap + it.hyp + it.margin;
        if next > limit {
            break;
        }
        used = next;
        end += 1;
    }
    end
}

/// Resolves the flexible lengths of one line (CSS Flexbox 9.7) in at most `max_passes` passes and
/// returns the number of passes. Items not frozen by then keep their last size, clamped to their
/// limits.
///
/// The sums are rebuilt in every pass. Subtracting frozen items from a running total drifts in
/// `f32`, and one ulp can flip the `factor < 1.0` test and change the layout.
pub(crate) fn resolve_lengths(items: &mut [Item], avail: f32, max_passes: usize) -> usize {
    let hyp_outer: f32 = items.iter().map(|i| i.hyp + i.margin).sum();
    let growing = hyp_outer < avail;
    let factor = |i: &Item| if growing { i.grow } else { i.shrink };
    let weight = |i: &Item| if growing { i.grow } else { i.shrink * i.base };
    let mut sums = LineSums::default();
    for it in items.iter_mut() {
        it.target = it.hyp;
        let f = factor(it);
        it.frozen = f == 0.0 || (growing && it.base > it.hyp) || (!growing && it.base < it.hyp);
        sums.add(it, f, weight(it));
    }
    let initial_free = avail - sums.used;
    let max_passes = max_passes.min(items.len() + 1);
    let mut passes = 0;
    while sums.unfrozen > 0 && passes < max_passes {
        passes += 1;
        let mut free = avail - sums.used;
        if sums.factor < 1.0 {
            let scaled = initial_free * sums.factor;
            if scaled.abs() < free.abs() {
                free = scaled;
            }
        }
        let mut total_violation = 0.0f32;
        for it in items.iter_mut().filter(|i| !i.frozen) {
            let share = if sums.weight > 0.0 {
                free * weight(it) / sums.weight
            } else {
                0.0
            };
            let want = it.base + share; // may be negative, which counts as a min violation
            let got = clamp(want, it.min, it.max);
            it.target = got;
            it.violation = got - want;
            total_violation += it.violation;
        }
        sums = LineSums::default();
        for it in items.iter_mut() {
            if !it.frozen {
                let v = it.violation;
                it.frozen = total_violation == 0.0
                    || (total_violation > 0.0 && v > 0.0)
                    || (total_violation < 0.0 && v < 0.0);
            }
            sums.add(it, factor(it), weight(it));
        }
    }
    for it in items.iter_mut() {
        it.target = clamp(it.target, it.min, it.max);
    }
    passes
}

/// Totals of a line for one pass of [`resolve_lengths`].
#[derive(Default)]
struct LineSums {
    used: f32,
    factor: f32,
    weight: f32,
    unfrozen: usize,
}

impl LineSums {
    fn add(&mut self, it: &Item, factor: f32, weight: f32) {
        self.used += (if it.frozen { it.target } else { it.base }) + it.margin;
        if !it.frozen {
            self.factor += factor;
            self.weight += weight;
            self.unfrozen += 1;
        }
    }
}

pub(crate) fn layout_root(
    t: &mut LayoutTree,
    root: NodeId,
    avail: (f32, f32),
    m: &mut dyn Measure,
) {
    let cx = &mut Pass {
        m,
        reach: 0,
        cut_at: Vec::new(),
    };
    let (aw, ah) = (fin(avail.0), fin(avail.1));
    let s = style_of(t, root);
    let (mh, mv) = margin_sum(&s.margin);
    let (iw, ih) = ((aw - mh).max(0.0), (ah - mv).max(0.0));
    // The root fills the space available unless its style sets a size.
    let forced = (
        resolve(s.width, Some(aw)).is_none().then_some(iw),
        resolve(s.height, Some(ah)).is_none().then_some(ih),
    );
    let (w, h) = child_size(
        t,
        root,
        (Some(aw), Some(ah)),
        (Some(iw), Some(ih)),
        forced,
        cx,
        0,
    );
    let frame = LayoutFrame {
        x: s.margin.start,
        y: s.margin.top,
        w,
        h,
    };
    layout_node(t, root, frame, cx, 0);
    for &id in &cx.cut_at {
        zero_cut_off(t, id);
    }
    if cx.reach <= MAX_DEPTH {
        t.depth_warned = false;
    } else if !t.depth_warned {
        t.depth_warned = true;
        t.depth_cuts = t.depth_cuts.saturating_add(1);
    }
}

/// Zeroes the frames below `id`, whose children were left out, and forgets their layouts.
/// Iterative, because the subtree can be arbitrarily deep. [`fit_caches`] deals with their cached
/// sizes.
fn zero_cut_off(t: &mut LayoutTree, id: NodeId) {
    let mut stack: Vec<NodeId> = t.node(id).map(|n| n.children.clone()).unwrap_or_default();
    while let Some(id) = stack.pop() {
        let Some(node) = t.node_mut(id) else { continue };
        node.frame = LayoutFrame::default();
        node.laid_out = None;
        stack.extend_from_slice(&node.children);
    }
}

/// Sets the frame of a node at `depth` and lays out its children. Skipped when the node is clean
/// and was already laid out at this size.
fn layout_node(
    t: &mut LayoutTree,
    id: NodeId,
    frame: LayoutFrame,
    cx: &mut Pass<'_>,
    depth: usize,
) {
    let (w, h) = (frame.w, frame.h);
    let key = (w.to_bits(), h.to_bits());
    fit_caches(t, id, depth);
    let Some(node) = t.node_mut(id) else { return };
    node.frame = frame;
    if !node.dirty && node.laid_out == Some(key) {
        reuse(t, id, cx, depth);
        return;
    }
    let s = node.style;
    let measured = node.measured_leaf;
    let kids: Vec<NodeId> = node.children.clone();
    let outer = enter(cx, depth);
    if !measured && !kids.is_empty() {
        if cut_below(cx, depth) {
            cx.cut_at.push(id);
        } else {
            layout_children(t, id, &s, &kids, (w, h), cx, depth);
        }
    }
    leave(t, id, cx, depth, outer);
    if let Some(node) = t.node_mut(id) {
        node.dirty = false;
        node.laid_out = Some(key);
    }
}

/// Lays out the children of `id`, a node at `depth` with border-box size `(w, h)`.
fn layout_children(
    t: &mut LayoutTree,
    id: NodeId,
    s: &LayoutStyle,
    kids: &[NodeId],
    (w, h): (f32, f32),
    cx: &mut Pass<'_>,
    depth: usize,
) {
    let row = s.direction == Direction::Row;
    let (ph, pv) = pad_sum(s);
    let (cw, ch) = ((w - ph).max(0.0), (h - pv).max(0.0));
    let pct: O2 = (Some(cw), Some(ch));
    let (cmain, ccross) = swap(row, cw, ch);
    let (pad_main, pad_cross) = swap(row, s.padding.start, s.padding.top);

    let avail = flow_space(t, id, s, (w, h), cx, depth);
    let (items, main) = flow(t, id, pct, avail, (Some(cmain), wraps(s)), cx, depth);

    if wraps(s) && !items.is_empty() && line_end(t, &items, 0, main, s.gap) < items.len() {
        place_lines(
            t,
            s,
            &items,
            (main, ccross),
            (pad_main, pad_cross),
            cx,
            depth,
        );
    } else {
        place_line(
            t,
            s,
            &items,
            (main, ccross),
            (pad_main, pad_cross),
            cx,
            depth,
        );
    }

    for &kid in kids {
        let cs = style_of(t, kid);
        if cs.position != Position::Absolute {
            continue;
        }
        layout_absolute(t, kid, &cs, (w, h), cx, depth + 1);
    }
}

/// The space offered to the children of `id` while their main sizes are found: its content box, in
/// most cases.
///
/// No cross size is offered when the box got its cross size from its content and holds a child with
/// an aspect ratio. The box was measured with none offered. Offered one, the child would derive a
/// larger main size from it and outgrow the box.
fn flow_space(
    t: &mut LayoutTree,
    id: NodeId,
    s: &LayoutStyle,
    (w, h): (f32, f32),
    cx: &mut Pass<'_>,
    depth: usize,
) -> O2 {
    let row = s.direction == Direction::Row;
    let (ph, pv) = pad_sum(s);
    let content = (Some((w - ph).max(0.0)), Some((h - pv).max(0.0)));
    let Some(parent) = t.node(id).and_then(|n| n.parent) else {
        return content;
    };
    let ps = style_of(t, parent);
    let pct = t.node(parent).map_or((None, None), |n| {
        let (pph, ppv) = pad_sum(&ps);
        (
            Some((n.frame.w - pph).max(0.0)),
            Some((n.frame.h - ppv).max(0.0)),
        )
    });
    let (cross_dim, cross_pct) = if row {
        (s.height, pct.1)
    } else {
        (s.width, pct.0)
    };
    let along_parent_main = ps.direction != s.direction && s.position == Position::Relative;
    let ratio_child = t.node(id).is_some_and(|n| {
        n.children.iter().any(|&c| {
            let cs = style_of(t, c);
            cs.position == Position::Relative && cs.aspect_ratio.is_some()
        })
    });
    if !along_parent_main || !ratio_child || resolve(cross_dim, cross_pct).is_some() {
        return content;
    }
    let (main, cross) = swap(row, w, h);
    let (aw, ah) = swap(row, Some(main), None);
    let (mw, mh) = intrinsic(t, id, (aw, ah), (aw, ah), cx, depth);
    let (min, max) = Limits::of(s, pct).axis(row, false);
    if clamp(swap(row, mh, mw).0, min, max) != cross {
        return content;
    }
    let (content_main, _) = swap(row, content.0, content.1);
    swap(row, content_main, None)
}

/// Places `items` on one line in the content box of size `(cmain, ccross)` that starts at
/// `(pad_main, pad_cross)`.
fn place_line(
    t: &mut LayoutTree,
    s: &LayoutStyle,
    items: &[Item],
    (cmain, ccross): (f32, f32),
    (pad_main, pad_cross): (f32, f32),
    cx: &mut Pass<'_>,
    depth: usize,
) {
    let row = s.direction == Direction::Row;
    let pct: O2 = swap(row, Some(cmain), Some(ccross));

    let mut placed: Vec<(f32, f32)> = Vec::with_capacity(items.len()); // (cross size, cross position)
    for it in items {
        let cs = style_of(t, it.id);
        let (_, cm_cross) = axis_margins(row, &cs);
        let (_, ms_cross) = swap(row, cs.margin.start, cs.margin.top);
        let avail_cross = (ccross - cm_cross).max(0.0);
        let align = cs.align_self.unwrap_or(s.align_items);
        let (_, pct_cross) = swap(row, pct.0, pct.1);
        let lim = Limits::of(&cs, pct);
        let (cmin, cmax) = lim.axis(row, false);
        // A box with a ratio takes its cross size from its main size instead.
        let stretch = cs.aspect_ratio.is_none() && stretched(s, &cs, pct_cross);
        let forced_cross = stretch.then(|| clamp(avail_cross, cmin, cmax));
        let (fw, fh) = swap(row, Some(it.target), forced_cross);
        let (aw, ah) = swap(row, None, Some(avail_cross));
        let (rw, rh) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
        let size = swap(row, rh, rw).0;
        let free = (avail_cross - size).max(0.0);
        let off = align_offset(align, free);
        placed.push((size, pad_cross + ms_cross + off));
    }

    let (lead, between) = justify_line(s, items, cmain);
    let mut cursor = pad_main + lead;
    for (it, &(cross, cross_pos)) in items.iter().zip(&placed) {
        let cs = style_of(t, it.id);
        let (ms_main, _) = swap(row, cs.margin.start, cs.margin.top);
        let main_pos = cursor + ms_main;
        let (x, y) = swap(row, main_pos, cross_pos);
        let (w, h) = swap(row, it.target, cross);
        layout_node(t, it.id, LayoutFrame { x, y, w, h }, cx, depth + 1);
        cursor += it.margin + it.target + s.gap + between;
    }
}

/// The cross offset of an item in a line with `free` space beside it.
fn align_offset(align: Align, free: f32) -> f32 {
    match align {
        Align::Start | Align::Stretch => 0.0,
        Align::Center => free / 2.0,
        Align::End => free,
    }
}

/// The space before the first item of a line and the extra space between its items.
fn justify_line(s: &LayoutStyle, items: &[Item], cmain: f32) -> (f32, f32) {
    let n = items.len();
    let gaps = s.gap * n.saturating_sub(1) as f32;
    let used: f32 = items.iter().map(|i| i.target + i.margin).sum::<f32>() + gaps;
    // Overflowing items stay at the start edge, where scrolling can reach them.
    let free = (cmain - used).max(0.0);
    let nf = n as f32;
    match s.justify {
        Justify::Start => (0.0, 0.0),
        Justify::Center => (free / 2.0, 0.0),
        Justify::End => (free, 0.0),
        Justify::SpaceBetween if n > 1 => (0.0, free / (nf - 1.0)),
        Justify::SpaceBetween => (0.0, 0.0),
        Justify::SpaceAround if n > 0 => (free / nf / 2.0, free / nf),
        Justify::SpaceEvenly if n > 0 => (free / (nf + 1.0), free / (nf + 1.0)),
        Justify::SpaceAround | Justify::SpaceEvenly => (0.0, 0.0),
    }
}

/// Places the `items` of a wrapping row on two or more lines, in the content box of size `(cmain,
/// ccross)` that starts at `(pad_main, pad_cross)`.
///
/// An item's cross size is found at its resolved main size (CSS Flexbox 9.4 step 7). The lines
/// share spare cross space equally (CSS `align-content: normal`).
fn place_lines(
    t: &mut LayoutTree,
    s: &LayoutStyle,
    items: &[Item],
    (cmain, ccross): (f32, f32),
    (pad_main, pad_cross): (f32, f32),
    cx: &mut Pass<'_>,
    depth: usize,
) {
    let row = s.direction == Direction::Row;
    let pct: O2 = swap(row, Some(cmain), Some(ccross));
    let (_, pct_cross) = swap(row, pct.0, pct.1);

    // The border-box cross size of each item, before any stretching.
    let mut hyp_cross: Vec<f32> = Vec::with_capacity(items.len());
    let (mut total, mut lines) = (0.0f32, 0usize);
    let mut start = 0;
    while start < items.len() {
        let end = line_end(t, items, start, cmain, s.gap);
        let mut tallest: f32 = 0.0;
        for it in &items[start..end] {
            let cs = style_of(t, it.id);
            let (_, cm_cross) = axis_margins(row, &cs);
            let avail_cross = (ccross - cm_cross).max(0.0);
            let (fw, fh) = swap(row, Some(it.target), None);
            let (aw, ah) = swap(row, None, Some(avail_cross));
            let (rw, rh) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
            let size = swap(row, rh, rw).0;
            hyp_cross.push(size);
            tallest = tallest.max(size + cm_cross);
        }
        if start > 0 {
            total += s.gap;
        }
        total += tallest;
        lines += 1;
        start = end;
    }
    let spare = (ccross - total).max(0.0) / lines as f32;

    let mut line_pos = pad_cross;
    let mut start = 0;
    while start < items.len() {
        let end = line_end(t, items, start, cmain, s.gap);
        let line = &items[start..end];
        let sizes = &hyp_cross[start..end];
        let mut tallest: f32 = 0.0;
        for (it, &size) in line.iter().zip(sizes) {
            let cs = style_of(t, it.id);
            let (_, cm_cross) = axis_margins(row, &cs);
            tallest = tallest.max(size + cm_cross);
        }
        let line_cross = tallest + spare;
        let (lead, between) = justify_line(s, line, cmain);
        let mut cursor = pad_main + lead;
        for (it, &hyp) in line.iter().zip(sizes) {
            let cs = style_of(t, it.id);
            let (_, cm_cross) = axis_margins(row, &cs);
            let (ms_main, ms_cross) = swap(row, cs.margin.start, cs.margin.top);
            let avail_cross = (line_cross - cm_cross).max(0.0);
            let align = cs.align_self.unwrap_or(s.align_items);
            let stretch = cs.aspect_ratio.is_none() && stretched(s, &cs, pct_cross);
            let size = if stretch {
                let (cmin, cmax) = Limits::of(&cs, pct).axis(row, false);
                let forced_cross = Some(clamp(avail_cross, cmin, cmax));
                let (fw, fh) = swap(row, Some(it.target), forced_cross);
                let (aw, ah) = swap(row, None, Some(avail_cross));
                let (rw, rh) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
                swap(row, rh, rw).0
            } else {
                hyp
            };
            let free = (avail_cross - size).max(0.0);
            let off = align_offset(align, free);
            let (x, y) = swap(row, cursor + ms_main, line_pos + ms_cross + off);
            let (w, h) = swap(row, it.target, size);
            layout_node(t, it.id, LayoutFrame { x, y, w, h }, cx, depth + 1);
            cursor += it.margin + it.target + s.gap + between;
        }
        line_pos += line_cross + s.gap;
        start = end;
    }
}

/// Places the absolute child `kid` at `depth` in its parent's border box of size `(w, h)`.
fn layout_absolute(
    t: &mut LayoutTree,
    kid: NodeId,
    cs: &LayoutStyle,
    (w, h): (f32, f32),
    cx: &mut Pass<'_>,
    depth: usize,
) {
    let i = cs.inset;
    let (mh, mv) = margin_sum(&cs.margin);
    let stretch_w = resolve(cs.width, Some(w)).is_none() && i.start.is_some() && i.end.is_some();
    let stretch_h = resolve(cs.height, Some(h)).is_none() && i.top.is_some() && i.bottom.is_some();
    let box_w = (w - i.start.unwrap_or(0.0) - i.end.unwrap_or(0.0) - mh).max(0.0);
    let box_h = (h - i.top.unwrap_or(0.0) - i.bottom.unwrap_or(0.0) - mv).max(0.0);
    let forced = (stretch_w.then_some(box_w), stretch_h.then_some(box_h));
    // As in CSS, a child without a bottom inset may be taller than its parent.
    let avail = (Some(box_w), i.bottom.map(|_| box_h));
    let (aw, ah) = child_size(t, kid, (Some(w), Some(h)), avail, forced, cx, depth);
    let x = match (i.start, i.end) {
        (Some(l), _) => l + cs.margin.start,
        (None, Some(r)) => w - r - cs.margin.end - aw,
        (None, None) => cs.margin.start,
    };
    let y = match (i.top, i.bottom) {
        (Some(tp), _) => tp + cs.margin.top,
        (None, Some(b)) => h - b - cs.margin.bottom - ah,
        (None, None) => cs.margin.top,
    };
    let frame = LayoutFrame { x, y, w: aw, h: ah };
    layout_node(t, kid, frame, cx, depth);
}

#[cfg(test)]
impl Item {
    pub(crate) fn flexible(
        id: NodeId,
        base: f32,
        min: f32,
        max: f32,
        grow: f32,
        shrink: f32,
    ) -> Self {
        Item {
            id,
            margin: 0.0,
            base,
            hyp: clamp(base, min, max),
            min,
            max,
            grow,
            shrink,
            target: 0.0,
            violation: 0.0,
            frozen: false,
        }
    }
    pub(crate) fn target(&self) -> f32 {
        self.target
    }
    pub(crate) fn limits(&self) -> (f32, f32) {
        (self.min, self.max)
    }
}
