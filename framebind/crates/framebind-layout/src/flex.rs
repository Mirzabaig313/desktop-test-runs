//! Flex layout (CSS Flexible Box Layout Level 1, section 9, simplified).
//!
//! Sizes are border-box. Every input is sanitised first (NaN, infinity and negatives become 0,
//! values are capped at [`MAX_DP`]), so frames are always finite and non-negative in size.
//! Simplifications: rows may wrap ([`FlexWrap`]) but columns never do, no `wrap-reverse` or
//! `align-content` choice, no `auto` margins, no margin collapsing, and an `Auto` minimum size
//! is 0 (not min-content).
//!
//! A row that wraps breaks its children into lines greedily, in order, by their outer
//! hypothetical main sizes; each line then resolves its flexible lengths and justifies on its
//! own. Its content size depends on the width it is given, like a text leaf's, and goes through
//! the same memoised [`intrinsic`] query, so a parent learns the wrapped height in the same pass.
//! A wrapping row whose children fit on one line at its content width, and at the width offered
//! to it, is measured and laid out exactly as without wrap (see [`measure_wrapping`]).

use crate::style::{
    Align, Dimension, Direction, Edges, FlexWrap, Justify, LayoutFrame, LayoutStyle, Offsets,
    Position,
};
use crate::tree::{LayoutTree, Measure, NodeId, SizeKey};

/// Largest size or offset, in dp: 2^23, the last value where `f32` still
/// resolves whole dp (above it the spacing between floats exceeds 1 dp), and
/// far from overflow in sums. A long scrolling content box (10 000 rows of
/// 72 dp is 720 000 dp) fits with room to spare; larger lists are virtualised.
pub const MAX_DP: f32 = 8_388_608.0;
const NONE_BITS: u32 = u32::MAX;
/// Deepest node laid out; the root is depth 0. Children of a node at this depth are left out:
/// zero size, never measured, never visited. Layout recurses once per level (four frames per
/// level when sizing content), and a debug build spends about 3 KiB of stack per level, so 256
/// levels take about 800 KiB of a 2 MiB thread stack (and far less in release). Real screens
/// nest a few dozen levels; only a runaway build (a view that contains itself, say) gets here.
/// Caches hold across depths only where the cap cuts a subtree the same way: a clean subtree
/// moved deeper is laid out again if the cap now reaches into it (see [`fit_caches`]).
pub(crate) const MAX_DEPTH: usize = 256;
/// Most passes of the freeze loop in [`resolve_lengths`]. Each pass freezes at least one item,
/// and forcing one more pass needs the space still to share to roughly halve, so `f32` sizes
/// under [`MAX_DP`] run out of precision after a few dozen; real rows settle in two or three.
/// The cap bounds a hostile row at 32 sweeps of its items instead of one per item. A row that
/// reaches it keeps the items still unfrozen at their last proposal, clamped to their limits,
/// so the line misses its available space by that last pass's total violation.
pub(crate) const MAX_FLEX_PASSES: usize = 32;
/// Most content-size answers a node keeps in its `sizes` cache, one per distinct query. A query
/// past the bound drops the oldest answer to make room; a dropped answer is computed again when
/// asked.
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

/// `Auto` and percentages of an unknown size give `None`.
fn resolve(d: Dimension, base: Option<f32>) -> Option<f32> {
    match d {
        Dimension::Auto => None,
        Dimension::Dp(v) => Some(fin(v)),
        Dimension::Percent(p) => base.map(|b| fin(fin(b) * fin(p).min(100.0) / 100.0)),
    }
}

/// Min wins over max, so `min > max` behaves as `max = min`.
fn clamp(v: f32, min: f32, max: f32) -> f32 {
    fin(v.min(max).max(min))
}

/// With an aspect ratio, one definite side of a box gives the other, held to the other's
/// limits; with both sides or neither definite the sides are as given.
fn by_ratio(ratio: Option<f32>, lim: &Limits, (dw, dh): O2) -> O2 {
    match (ratio, dw, dh) {
        (Some(r), Some(w), None) => (Some(w), Some(clamp(w / r, lim.min_h, lim.max_h))),
        (Some(r), None, Some(h)) => (Some(clamp(h * r, lim.min_w, lim.max_w)), Some(h)),
        _ => (dw, dh),
    }
}

/// Whether the in-flow child with style `cs` of a container with style `s` is stretched to its
/// line's cross size: aligned `Stretch`, with no definite cross size of its own against the
/// cross-axis percentage base `pct_cross`.
fn stretched(s: &LayoutStyle, cs: &LayoutStyle, pct_cross: Option<f32>) -> bool {
    let align = cs.align_self.unwrap_or(s.align_items);
    let cross_dim = if s.direction == Direction::Row {
        cs.height
    } else {
        cs.width
    };
    align == Align::Stretch && resolve(cross_dim, pct_cross).is_none()
}

/// The cross size an in-flow child with style `cs` takes while its main size is found: the
/// size its line would stretch it to (`limit`, the cross space offered less its margins, held
/// to its cross limits). A child with an aspect ratio takes it so its main size follows from
/// it. A child that holds a box with a ratio (`holds`, see [`holds_ratio`]) takes it so it is
/// measured at the cross size it is laid out at: a ratio box that grows, or has a percentage
/// size, or sits in a box that grows, then gives the child the size it has in the layout.
/// `None` for any other child, without that space, or when the child is not stretched.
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

/// Whether `id` has an in-flow descendant with an aspect ratio, reached through in-flow
/// boxes. Not only children: a ratio box in a cell that grows in a row takes its width from
/// the row's, so the row must be measured at the width it is stretched to.
fn holds_ratio(t: &mut LayoutTree, id: NodeId) -> bool {
    holds_ratio_within(t, id, MAX_DEPTH).0
}

/// [`holds_ratio`] looking at most `levels` levels down, and whether that bound cut the
/// search. An answer the bound did not cut is a fact of the subtree, kept on the node until
/// the node or a descendant is dirtied, so a layout pass asks each subtree once.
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

/// Box limits (min and max, width then height) with percentages resolved against `pct`.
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

    /// `(min, max)` on the main (`main == true`) or cross axis.
    fn axis(&self, row: bool, main: bool) -> (f32, f32) {
        let width = row == main;
        if width {
            (self.min_w, self.max_w)
        } else {
            (self.min_h, self.max_h)
        }
    }
}

/// One layout pass: the leaf measurer, how deep the current computation has gone, and the
/// nodes whose children the depth cap left out.
struct Pass<'a> {
    m: &'a mut dyn Measure,
    /// The deepest level reached since the node being computed was entered (see [`enter`]);
    /// past [`MAX_DEPTH`] when something below was left out. After the pass, the whole tree's.
    reach: usize,
    /// Nodes at [`MAX_DEPTH`] whose children this pass left out.
    cut_at: Vec<NodeId>,
}

/// Whether the children of a node at `depth` are past [`MAX_DEPTH`]; notes the cut if so.
fn cut_below(cx: &mut Pass<'_>, depth: usize) -> bool {
    let cut = depth >= MAX_DEPTH;
    if cut {
        cx.reach = cx.reach.max(depth + 1);
    }
    cut
}

/// Before `id`'s caches are used at `depth`: they were computed at `cache_depth` and reached
/// `reach` levels down. Moved to another depth, they still hold only if the cap cut the
/// subtree at neither depth, as an uncut layout does not depend on depth; otherwise they go.
/// A move does not dirty the moved subtree, so this is what keeps a cut (or an uncut layout)
/// from following a subtree to a depth where the cap falls differently.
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

/// Starts computing a node at `depth`; returns the outer reach for [`leave`].
fn enter(cx: &mut Pass<'_>, depth: usize) -> usize {
    std::mem::replace(&mut cx.reach, depth)
}

/// Ends computing `id` at `depth`: records how far down it reached, and passes that up.
fn leave(t: &mut LayoutTree, id: NodeId, cx: &mut Pass<'_>, depth: usize, outer: usize) {
    if let Some(node) = t.node_mut(id) {
        node.reach = node.reach.max(cx.reach - depth);
    }
    cx.reach = cx.reach.max(outer);
}

/// A cache hit on `id` at `depth`: the reach behind the cached result counts as reached.
fn reuse(t: &LayoutTree, id: NodeId, cx: &mut Pass<'_>, depth: usize) {
    if let Some(node) = t.node(id) {
        cx.reach = cx.reach.max(depth + node.reach);
    }
}

fn style_of(t: &LayoutTree, id: NodeId) -> LayoutStyle {
    t.node(id).map(|n| n.style).unwrap_or_default()
}

/// Final size of a child (border box). `pct` is the parent's definite content size, `avail` the
/// space the child may take (fit-content on `Auto` sizes), `forced` an externally decided size
/// (flex result or stretch). `depth` is the child's depth in the tree.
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
    // Fit-content: never wider than the space offered.
    let iw = avail.0.map_or(iw, |a| iw.min(fin(a)));
    let ih = avail.1.map_or(ih, |a| ih.min(fin(a)));
    let w = dw.unwrap_or_else(|| clamp(iw, lim.min_w, lim.max_w));
    if let Some(r) = s.aspect_ratio {
        // Neither side was definite: the height follows the width found from the content.
        return (w, clamp(w / r, lim.min_h, lim.max_h));
    }
    if wraps(&s) && dw.is_none() && dh.is_none() && w != measured_w {
        // A wrapping row's lines were broken at the width it measured, and its limits (or the
        // space offered) give it another: its height is the one of the lines at that width,
        // the width its layout breaks them at.
        let (_, ih) = intrinsic(t, id, (Some(w), ah), (Some(w), None), cx, depth);
        let ih = avail.1.map_or(ih, |a| ih.min(fin(a)));
        return (w, clamp(ih, lim.min_h, lim.max_h));
    }
    (w, dh.unwrap_or_else(|| clamp(ih, lim.min_h, lim.max_h)))
}

/// Content-based border-box size under an availability hint and optional definite sizes.
/// Memoised per node until the node or a descendant is dirtied.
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
    // The outer cross size of each item at its resolved main size.
    let outer_cross = |t: &mut LayoutTree, it: &Item, cx: &mut Pass<'_>| {
        let cs = style_of(t, it.id);
        let (_, cm_cross) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
        let limit = cross_limit.map(|c| (c - cm_cross).max(0.0));
        let (fw, fh) = swap(row, Some(it.target), None);
        let (aw, ah) = swap(row, None, limit);
        let (w, h) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
        swap(row, h, w).0 + cm_cross
    };
    let mut cross: f32 = 0.0;
    if wrapped {
        // The lines' tallest items and the gaps between the lines.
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

/// The content-size flow of a wrapping row (`s`, content sizes `content_def` and
/// `content_avail`): its items, its content width, the percentage base it used, and whether it
/// is measured in lines (`false`: as a single line, exactly as without wrap).
///
/// With a definite width the row breaks its lines at that width, its children's percentage
/// base, as its layout does. Without one, its width is decided here, and its layout runs
/// at that width, or at the width offered when a parent stretches it:
///
/// - Measured as without wrap (percentages `Auto`, as CSS sizes to content), the row gets its
///   content width `m`. If its children, with their percentages resolved against `m`, and
///   again against the width offered `a`, fit on one line at both, the row is measured as
///   without wrap. Its layout runs at `m` when it is sized to content and at `a` when a parent
///   stretches it (a width its own limits impose instead is definite, and measured again at
///   that width by [`child_size`]). One line fits at either, as checked here with the
///   layout's own percentage base and line breaking, so the layout takes the single-line
///   path: frame for frame what the same row without wrap gives. This cannot flip back and
///   forth: the checks only look at the two widths and decide once.
/// - Otherwise the row really wraps: it fills the width offered, with percentages of it, and
///   breaks its lines there. Fit-content or stretched, its layout then runs at that same
///   width, so measure and layout break the same lines and size the children at the same
///   widths. With no width offered it is measured on one line, as before; a parent that later
///   gives it a width measures it again at that width (see [`child_size`]).
///
/// Nothing here loops: at most four flows (as without wrap, the two checks, the wrapped one),
/// and the whole result is memoised by [`intrinsic`] like any other content size.
fn measure_wrapping(
    t: &mut LayoutTree,
    id: NodeId,
    s: &LayoutStyle,
    content_def: O2,
    content_avail: O2,
    cx: &mut Pass<'_>,
    depth: usize,
) -> (Vec<Item>, f32, O2, bool) {
    // A wrapping row is a row: its main size is the width.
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
    /// Margins on the main axis (start + end).
    margin: f32,
    base: f32,
    hyp: f32,
    min: f32,
    max: f32,
    grow: f32,
    shrink: f32,
    target: f32,
    /// The last pass's clamped size minus its unclamped one (CSS Flexbox 9.7 step 4d).
    violation: f32,
    frozen: bool,
}

/// Collects the in-flow children, resolves their main sizes and returns them with the content
/// main size. `pct` is the definite content size (percent base), `avail` the available content
/// size; `main_def` is the definite content main size, if any. Without one the container is
/// fit-content: the sum of the hypothetical sizes, shrunk to the available space. With `wrap`
/// the items resolve their lengths line by line (see [`line_end`]), otherwise as one line.
/// `depth` is the container's depth in the tree.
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
    let (_, avail_cross) = swap(row, avail.0, avail.1);
    let (avail_main, _) = swap(row, avail.0, avail.1);
    let kids: Vec<NodeId> = t.node(id).map(|n| n.children.clone()).unwrap_or_default();
    let mut items = Vec::new();
    for kid in kids {
        let cs = style_of(t, kid);
        if cs.position != Position::Relative {
            continue;
        }
        let (mm, cm) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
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
                // The walk runs only where `ratio_cross` would use its answer.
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
        // Each line on its own; one line is the whole row, exactly as without wrap.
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

/// Whether a container with style `s` wraps its children onto further lines: rows only.
fn wraps(s: &LayoutStyle) -> bool {
    s.wrap == FlexWrap::Wrap && s.direction == Direction::Row
}

/// The end (exclusive) of the line of a wrapping row that starts at `items[start]`, for a
/// content main size of `main` and a gap of `gap`: items are taken in order, by outer
/// hypothetical main size, while they fit. A line always takes at least one item, so a child
/// wider than the line has one of its own and each call moves on; breaking a row is linear.
///
/// Lines may run past `main` by a hundredth of a dp (or a millionth of `main`, if more): a
/// border-box size turned into a content size and back can lose an ulp, and items that fit
/// exactly must not wrap because of it. An item kept by that slack shrinks into the line.
///
/// `t` only counts the items looked at, in tests (see `LayoutTree::line_steps`).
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

/// "Resolve flexible lengths" (CSS Flexbox section 9.7) for one line, in at most `max_passes`
/// passes; returns the number of passes. Items still unfrozen after the last pass keep their
/// last proposal, clamped to their limits.
///
/// Each pass is two sweeps and allocates nothing: one proposes sizes, the other freezes items
/// and gathers the sums the next pass needs. Those sums are rebuilt in item order, as a fresh
/// sum would be, rather than kept as running totals: subtracting frozen items would drift in
/// `f32`, and the `factor_sum < 1.0` rule turns a drift of one ulp into a different layout.
pub(crate) fn resolve_lengths(items: &mut [Item], avail: f32, max_passes: usize) -> usize {
    let hyp_outer: f32 = items.iter().map(|i| i.hyp + i.margin).sum();
    let growing = hyp_outer < avail;
    let factor = |i: &Item| if growing { i.grow } else { i.shrink };
    let weight = |i: &Item| if growing { i.grow } else { i.shrink * i.base };
    // Per pass: the space taken (frozen items at their target, the rest at their base, plus
    // margins), and the flex factors, weights and count of the unfrozen items.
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
            let want = it.base + share; // unfloored: a floor at 0 counts as a min violation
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

/// The sums one pass of [`resolve_lengths`] reads, gathered item by item in line order.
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
    // The root fills the viewport unless its style says otherwise.
    let forced = (
        if resolve(s.width, Some(aw)).is_none() {
            Some(iw)
        } else {
            None
        },
        if resolve(s.height, Some(ah)).is_none() {
            Some(ih)
        } else {
            None
        },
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
        // Counted for the caller to report (see `LayoutTree::take_depth_cuts`).
        t.depth_warned = true;
        t.depth_cuts = t.depth_cuts.saturating_add(1);
    }
}

/// Zeroes the frames of the subtrees below `id`, a node at [`MAX_DEPTH`] whose children were
/// left out, and forgets their layouts so they are laid out again once they fit. Iterative, as
/// what hangs below can be arbitrarily deep. Their content-size caches stay: [`fit_caches`]
/// checks those against the depth they are next used at.
fn zero_cut_off(t: &mut LayoutTree, id: NodeId) {
    let mut stack: Vec<NodeId> = t.node(id).map(|n| n.children.clone()).unwrap_or_default();
    while let Some(id) = stack.pop() {
        let Some(node) = t.node_mut(id) else { continue };
        node.frame = LayoutFrame::default();
        node.laid_out = None;
        stack.extend_from_slice(&node.children);
    }
}

/// Sets the node's frame and lays out its children for the frame's border-box size. Skipped
/// when the node is clean and was already laid out at this size. `depth` is the node's depth.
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
    // `main` is `cmain`: a frame's size is already finite and in range.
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

    // Absolute children: placed within the padding box, which is the whole border box (no
    // borders), and not part of the flow.
    for &kid in kids {
        let cs = style_of(t, kid);
        if cs.position != Position::Absolute {
            continue;
        }
        layout_absolute(t, kid, &cs, (w, h), cx, depth + 1);
    }
}

/// The space [`layout_children`] offers the children of `id` (style `s`, border box `(w, h)`,
/// at `depth`) while their main sizes are found: its content box, or that box with no cross
/// size when the cross size is its content's own. That is so for a box laid along its
/// parent's main axis, with no cross size of its own, that holds a ratio child, and whose
/// frame has the cross size its content measures with none offered. Offered that size, the
/// ratio child would take it as its cross size and grow its main size, and its cross size
/// with it, past what the box was measured for; offered none, as when the box was measured,
/// measure and layout agree.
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

/// Places `items`, the in-flow children of a container at `depth` with style `s`, on one line
/// filling the content box of size `(cmain, ccross)` that starts at `(pad_main, pad_cross)`.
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

    // Cross size and alignment offset of each item.
    let mut placed: Vec<(f32, f32, f32)> = Vec::with_capacity(items.len()); // (cross size, cross offset, margin start cross)
    for it in items {
        let cs = style_of(t, it.id);
        let (_, cm_cross) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
        let (_, ms_cross) = swap(row, cs.margin.start, cs.margin.top);
        let avail_cross = (ccross - cm_cross).max(0.0);
        let align = cs.align_self.unwrap_or(s.align_items);
        let (_, pct_cross) = swap(row, pct.0, pct.1);
        let lim = Limits::of(&cs, pct);
        let (cmin, cmax) = lim.axis(row, false);
        // A box with a ratio takes its cross size from its main size instead.
        let stretch = cs.aspect_ratio.is_none() && stretched(s, &cs, pct_cross);
        let forced_cross = if stretch {
            Some(clamp(avail_cross, cmin, cmax))
        } else {
            None
        };
        let (fw, fh) = swap(row, Some(it.target), forced_cross);
        let (aw, ah) = swap(row, None, Some(avail_cross));
        let (rw, rh) = child_size(t, it.id, pct, (aw, ah), (fw, fh), cx, depth + 1);
        let size = swap(row, rh, rw).0;
        let free = (avail_cross - size).max(0.0);
        let off = match align {
            Align::Start | Align::Stretch => 0.0,
            Align::Center => free / 2.0,
            Align::End => free,
        };
        placed.push((size, pad_cross + ms_cross + off, ms_cross));
    }

    // Main-axis distribution.
    let (lead, between) = justify_line(s, items, cmain);
    let mut cursor = pad_main + lead;
    for (it, &(cross, cross_pos, _)) in items.iter().zip(&placed) {
        let cs = style_of(t, it.id);
        let (ms_main, _) = swap(row, cs.margin.start, cs.margin.top);
        let main_pos = cursor + ms_main;
        let (x, y) = swap(row, main_pos, cross_pos);
        let (cw_, ch_) = swap(row, it.target, cross);
        let frame = LayoutFrame {
            x,
            y,
            w: cw_,
            h: ch_,
        };
        layout_node(t, it.id, frame, cx, depth + 1);
        cursor += it.margin + it.target + s.gap + between;
    }
}

/// The space before the first item of a line and between its items, for `s.justify` and a
/// content main size of `cmain`.
fn justify_line(s: &LayoutStyle, items: &[Item], cmain: f32) -> (f32, f32) {
    let n = items.len();
    let gaps = s.gap * n.saturating_sub(1) as f32;
    let used: f32 = items.iter().map(|i| i.target + i.margin).sum::<f32>() + gaps;
    // Free space is never negative here: overflow stays at the start edge so positions stay >= 0.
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

/// Places `items`, the in-flow children of a wrapping row at `depth` with style `s`, on the
/// two or more lines [`line_end`] breaks them into, in the content box of size
/// `(cmain, ccross)` that starts at `(pad_main, pad_cross)`.
///
/// Each item's hypothetical cross size is found once, at its resolved main size with the
/// content box's cross size available (CSS Flexbox 9.4 step 7); a line is as tall as its
/// tallest item. A content box taller than the lines and the gaps between them shares the rest
/// equally between the lines (CSS `align-content: normal`). Within its line an item is then
/// stretched (laid out again at the line's cross size) or aligned like a single line's.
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

    // Each item's hypothetical cross size (border box), and the lines' total cross size.
    let mut hyp_cross: Vec<f32> = Vec::with_capacity(items.len());
    let (mut total, mut lines) = (0.0f32, 0usize);
    let mut start = 0;
    while start < items.len() {
        let end = line_end(t, items, start, cmain, s.gap);
        let mut tallest: f32 = 0.0;
        for it in &items[start..end] {
            let cs = style_of(t, it.id);
            let (_, cm_cross) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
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
            let (_, cm_cross) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
            tallest = tallest.max(size + cm_cross);
        }
        let line_cross = tallest + spare;
        let (lead, between) = justify_line(s, line, cmain);
        let mut cursor = pad_main + lead;
        for (it, &hyp) in line.iter().zip(sizes) {
            let cs = style_of(t, it.id);
            let (_, cm_cross) = swap(row, margin_sum(&cs.margin).0, margin_sum(&cs.margin).1);
            let (ms_main, ms_cross) = swap(row, cs.margin.start, cs.margin.top);
            let avail_cross = (line_cross - cm_cross).max(0.0);
            let align = cs.align_self.unwrap_or(s.align_items);
            // A box with a ratio takes its cross size from its main size instead.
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
            let off = match align {
                Align::Start | Align::Stretch => 0.0,
                Align::Center => free / 2.0,
                Align::End => free,
            };
            let (x, y) = swap(row, cursor + ms_main, line_pos + ms_cross + off);
            let (w, h) = swap(row, it.target, size);
            layout_node(t, it.id, LayoutFrame { x, y, w, h }, cx, depth + 1);
            cursor += it.margin + it.target + s.gap + between;
        }
        line_pos += line_cross + s.gap;
        start = end;
    }
}

/// Places `kid`, an absolute child at `depth`, in its parent's padding box of size `(w, h)`.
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
    // With no bottom inset nothing below limits an automatic height: the child is as tall as
    // its content and may overflow its parent, as in CSS (placed below it, `box_h` is 0).
    let avail = (Some(box_w), i.bottom.map(|_| box_h));
    let (aw, ah) = child_size(t, kid, (Some(w), Some(h)), avail, forced, cx, depth);
    // Start/top win when set; otherwise end/bottom anchor; neither: the padding-box start.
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
