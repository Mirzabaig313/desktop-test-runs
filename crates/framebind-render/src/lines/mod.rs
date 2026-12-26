//! Which pipeline draws each line under stage 1: the clamped line, which has no clip test, or
//! today's line, which has.
//!
//! The other kinds are cut to their clip in the vertex stage (`clip/mod.rs`), because their
//! rectangles are axis-aligned. A line is a turned rectangle, so no axis-aligned clamp can
//! express a clip on it. A line needs no clip test when none of the pixels its quad covers lies
//! outside its clip, and that is a question about where the quad is: [`line_inside_clip`] asks
//! it of the quad's four corners.
//!
//! **The rule.** The quad is `line.wgsl`'s: the segment's rectangle grown by the half-width
//! plus [`LINE_FEATHER_PAD`](crate::scene::LINE_FEATHER_PAD) on every side and turned along the
//! segment (`cost/mod.rs`'s `line_quad`, the one place the corners are computed). Let `s` be the
//! clip snapped to whole pixels and to the surface (`clip::snap_clip`). The line is inside when
//! `s` holds a pixel and all four corners are finite and lie in `s` on each axis:
//!
//! - a side of `s` that is not on the surface's edge is closed: a corner may lie on it and no
//!   further. A pixel centre is half a pixel from every whole-pixel edge, so a quad that stops
//!   on the edge covers no centre outside `s`, and `s` holds the centres the clip test keeps
//!   (`clip/mod.rs`). Closed is safe, and conservative by up to half a pixel;
//! - a side of `s` on the surface's edge (`x == 0`, `x + w == width`, and the same on `y`) is
//!   open: nothing past the surface's edge is written, because the scissor equals the render
//!   area, which lies inside the swapchain's extent, so a corner may lie past it by up to
//!   [`MAX_LINE_OVERHANG_PX`]. A full-width divider, whose quad reaches past both sides, is
//!   inside under a full-width clip.
//!
//! **The precondition.** `surface` covers every area the pass can shade: `record` and the lab
//! pass the swapchain's extent, and a smaller render area (a damage `LOAD` pass) is on the safe
//! side of it.
//!
//! **What keeps the test.** A NaN or infinite corner, a corner past an open side by more than
//! [`MAX_LINE_OVERHANG_PX`] (the bound keeps the `f32` corner arithmetic within half a pixel of
//! the `f64` rule on the closed sides), and a clip that keeps no pixel. The pad is what the
//! shader's quad reaches, not what its coverage reaches, so a line whose stroke fills its clip
//! but whose quad crosses a closed side keeps the test.
//!
//! **Runs.** A batch of lines draws as runs of one route each, in the order the lines were
//! pushed: a line over another line must stay over it, so the lines are never sorted by route.
//! A batch whose lines all route one way is one run and one draw; each change of route adds a
//! draw. [`LineRoutes`] holds the route of each line the ring kept for a frame as one bit,
//! filled once where the frame's instances are written and read while its draws are recorded;
//! the ring's budget bounds it, a line the ring dropped is not routed, and it reuses its words,
//! so a frame whose lines fit what an earlier frame needed allocates nothing.

use std::ops::{Range, RangeInclusive};

use crate::clip::snap_clip;
use crate::cost::line_quad;
use crate::geometry::{Rect, Size};
use crate::scene::{Kind, Line, Scene};

/// How one line is drawn under stage 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineRoute {
    /// With today's line shader, which tests each pixel against the clip.
    WithClipTest,
    /// With the clamped line shader, which does not: the line lies inside its clip.
    WithoutClipTest,
}

impl LineRoute {
    /// The route of `line` under `clip` on `surface`: without the clip test exactly when
    /// [`line_inside_clip`] says so.
    pub(crate) fn of(line: &Line, clip: Rect, surface: Size) -> Self {
        if line_inside_clip(line, clip, surface) {
            Self::WithoutClipTest
        } else {
            Self::WithClipTest
        }
    }
}

/// How far past an open side of the snapped clip (a side on the surface's edge) a line's quad
/// may reach, in px, and still draw with no clip test. A corner farther out, in either
/// direction, keeps the test. It also keeps the `f32` arithmetic of the corners within half a
/// pixel of the `f64` rule that decides.
pub(crate) const MAX_LINE_OVERHANG_PX: u32 = 16_384;

/// Whether every pixel the line's quad covers is inside `clip` snapped to `surface`, so the line
/// can draw with no clip test. The module doc has the rule and the precondition on `surface`.
pub(crate) fn line_inside_clip(line: &Line, clip: Rect, surface: Size) -> bool {
    let snapped = snap_clip(clip.to_array(), surface);
    if snapped.is_empty() {
        return false;
    }
    let xs = allowed_span(snapped.x, snapped.w, surface.w);
    let ys = allowed_span(snapped.y, snapped.h, surface.h);
    // `contains` is false for a NaN and for an infinity, so such a corner keeps the test.
    line_quad(line)
        .points()
        .iter()
        .all(|[x, y]| xs.contains(x) && ys.contains(y))
}

/// Where a corner may lie on one axis: the snapped columns (or rows) `start..start + len` of a
/// surface `limit` px long, closed, with a side on the surface's edge open by
/// [`MAX_LINE_OVERHANG_PX`].
fn allowed_span(start: u32, len: u32, limit: u32) -> RangeInclusive<f64> {
    let overhang = f64::from(MAX_LINE_OVERHANG_PX);
    let end = start.saturating_add(len);
    let low = if start == 0 {
        -overhang
    } else {
        f64::from(start)
    };
    let high = if end >= limit {
        f64::from(limit) + overhang
    } else {
        f64::from(end)
    };
    low..=high
}

/// The route of each line of a frame, one bit per line.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) struct LineRoutes {
    /// Bit `i` is set when line `i` draws without the clip test.
    bits: Vec<u64>,
    /// How many lines the bits describe; a line past it is not routed.
    len: u32,
}

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
impl LineRoutes {
    pub(crate) const fn new() -> Self {
        Self {
            bits: Vec::new(),
            len: 0,
        }
    }

    /// Routes the first `kept` lines of `scene` on `surface`: the ones the ring kept for the
    /// frame (the packed count of the line array), so the ring's budget bounds the words and a
    /// dropped line is not routed. Grows the words only for a frame with more kept lines than
    /// any earlier one.
    pub(crate) fn fill(&mut self, scene: &Scene, surface: Size, kept: u32) {
        let count = scene.lines.len().min(kept as usize);
        self.bits.clear();
        self.bits.resize(count.div_ceil(WORD_BITS), 0);
        self.len = u32::try_from(count).unwrap_or(u32::MAX);
        for (i, c) in scene.lines.iter().take(count).enumerate() {
            if LineRoute::of(&c.item, c.clip, surface) == LineRoute::WithoutClipTest {
                self.bits[i / WORD_BITS] |= 1 << (i % WORD_BITS);
            }
        }
    }

    /// The route of line `i`: with the test for a line that was not filled, which is right for
    /// any line.
    fn route(&self, i: u32) -> LineRoute {
        if i >= self.len {
            return LineRoute::WithClipTest;
        }
        let i = i as usize;
        if (self.bits[i / WORD_BITS] >> (i % WORD_BITS)) & 1 == 1 {
            LineRoute::WithoutClipTest
        } else {
            LineRoute::WithClipTest
        }
    }

    /// The runs of `range`, a batch of lines or a part of one, in order.
    pub(crate) fn runs(&self, range: Range<u32>) -> impl Iterator<Item = (LineRoute, Range<u32>)> {
        runs_of(range, |i| self.route(i))
    }
}

const WORD_BITS: usize = u64::BITS as usize;

/// The runs of `range` in which `route` gives one route, in order: each run starts where the
/// last ended, and the runs cover `range` exactly.
fn runs_of(
    range: Range<u32>,
    route: impl Fn(u32) -> LineRoute,
) -> impl Iterator<Item = (LineRoute, Range<u32>)> {
    let end = range.end;
    let mut next = range.start;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let start = next;
        let this = route(start);
        next += 1;
        while next < end && route(next) == this {
            next += 1;
        }
        Some((this, start..next))
    })
}

/// How many draws the clamped routing adds to `scene`'s line batches: one for each change of
/// route among the first `kept` lines, the ones the ring kept (a dropped line is not drawn). It
/// allocates nothing.
pub(crate) fn extra_line_draws(scene: &Scene, surface: Size, kept: u32) -> usize {
    let mut extra = 0;
    scene.for_each_batch(|batch| {
        let range = batch.range.start..batch.range.end.min(kept);
        if batch.kind != Kind::Line || range.is_empty() {
            return;
        }
        let route = |i: u32| {
            let c = &scene.lines[i as usize];
            LineRoute::of(&c.item, c.clip, surface)
        };
        extra += runs_of(range, route).count().saturating_sub(1);
    });
    extra
}

#[cfg(test)]
mod tests;
