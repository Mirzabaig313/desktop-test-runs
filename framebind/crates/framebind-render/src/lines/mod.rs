//! Chooses the pipeline of each line when the clamped pipelines draw.
//!
//! A line is a rotated rectangle, so its clip cannot be applied by clamping vertices. A line that
//! lies inside its clip needs no clip test at all, and any other line keeps the test. Lines are
//! drawn in runs of one choice, in push order, since a line may lie over another.
//!
//! `surface` must cover everything the pass can shade.

use std::ops::{Range, RangeInclusive};

use crate::clip::snap_clip;
use crate::cost::line_quad;
use crate::draw_plan::runs_by;
use crate::geometry::{Rect, Size};
use crate::scene::{Kind, Line, Scene};

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineRoute {
    /// With a clip test per pixel. Right for any line.
    WithClipTest,
    /// Without one, because the line lies inside its clip.
    WithoutClipTest,
}

impl LineRoute {
    pub(crate) fn of(line: &Line, clip: Rect, surface: Size) -> Self {
        if line_inside_clip(line, clip, surface) {
            Self::WithoutClipTest
        } else {
            Self::WithClipTest
        }
    }
}

/// How far a line may reach past the surface and still draw without a clip test, in px. Up to here
/// the shader's `f32` corners stay within half a pixel of the `f64` ones tested here.
pub(crate) const MAX_LINE_OVERHANG_PX: u32 = 16_384;

/// Whether every pixel of the line's quad is inside `clip`.
///
/// The corners must lie in the clip snapped to whole pixels. They may lie on its edge, since a
/// pixel centre is half a pixel away from it. On the surface's own edge they may lie past it, since
/// nothing is drawn there.
pub(crate) fn line_inside_clip(line: &Line, clip: Rect, surface: Size) -> bool {
    let snapped = snap_clip(clip.to_array(), surface);
    if snapped.is_empty() {
        return false;
    }
    let xs = allowed_span(snapped.x, snapped.w, surface.w);
    let ys = allowed_span(snapped.y, snapped.h, surface.h);
    // False for NaN and infinity.
    line_quad(line)
        .points()
        .iter()
        .all(|[x, y]| xs.contains(x) && ys.contains(y))
}

/// Where a corner may lie on one axis, for a clip of `start..start + len` on a surface of `limit`
/// px.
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

/// The route of each line of a frame.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) struct LineRoutes {
    /// Bit `i` is set when line `i` needs no clip test.
    bits: Vec<u64>,
    /// The number of lines with a valid bit.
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

    /// Routes the first `kept` lines, those the ring holds.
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

    /// A line past the end keeps the clip test, which is right for any line.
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

    /// Splits `range` into runs of one route, in order.
    pub(crate) fn runs(&self, range: Range<u32>) -> impl Iterator<Item = (LineRoute, Range<u32>)> {
        runs_by(range, |i| self.route(i))
    }
}

const WORD_BITS: usize = u64::BITS as usize;

/// How many draws the routing adds to the line batches: one per change of route among the first
/// `kept` lines.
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
        extra += runs_by(range, route).count().saturating_sub(1);
    });
    extra
}

#[cfg(test)]
mod tests;
