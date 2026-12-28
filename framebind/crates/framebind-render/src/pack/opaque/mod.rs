//! The opaque path: an opaque quad is cut into a flat interior, drawn without blending, and up to
//! four strips around it, drawn by the quad shader with a smaller clip.
//!
//! An interior must equal the quad shader's output, which is the plain fill where `d + border_width
//! <= -0.5`. Pixels are therefore kept [`INTERIOR_MARGIN_PX`] inside the border and out of the
//! corner squares. The shader's `f32` error in `d` is below 1/128 px, half that margin. The error
//! comes from the GPU's `length`, so no CPU test would catch a margin that is too small.
//!
//! Paint order is kept by depth ([`sequence_depth`]) or, on a device without depth, by [`Run`]s.

use std::ops::Range;

use crate::clip::{PixelRect, area, intersect, snap_clip};
use crate::damage::extent_of;
use crate::geometry::{Rect, Size};
use crate::instances::{OpaqueInstance, QuadInstance};
use crate::pack::SceneArray;
use crate::renderer_config::{OpaquePathPlan, RendererConfig};
use crate::scene::{Batch, Bounds, Kind, Scene};

/// The highest paint-order number of a frame drawn with depth. Numbers are two steps of a 16-bit
/// attachment apart.
pub(crate) const MAX_DEPTH_SEQUENCE: u32 = 32_767;

/// The steps of a 16-bit normalised depth attachment.
const DEPTH_STEPS: f32 = 65_535.0;

/// A frame has more numbers than [`MAX_DEPTH_SEQUENCE`], so it is drawn in runs.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const WARN_DEPTH_SEQUENCE_FULL: &str = "DepthSequenceFull";

/// Whether the config chooses the opaque path. The packer and the backend's pipelines must agree on
/// it.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn opaque_path_choice(config: &RendererConfig) -> bool {
    config.opaque_path_plan() == OpaquePathPlan::On
}

/// The most pieces a run remembers.
pub(crate) const MAX_RUN_PIECES: usize = 64;

/// The pieces of a split frame did not fit the ring, so it was packed uncut.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const WARN_OPAQUE_SPLIT_SKIPPED: &str = "OpaqueSplitSkipped";

/// Consecutive quads that are drawn as their interiors first, then their strips and whole quads.
///
/// That is painter's order only while no interior overlaps a piece of an earlier quad of the run,
/// so such a quad starts a new run, as does an instance of another kind. Under
/// [`FrameOrdering::Depth`] overlaps do not matter and only another kind ends a run.
///
/// The ranges count in paint order. The runs together cover every quad, interior and piece once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// Indices into the scene's quads.
    pub(crate) source: Range<u32>,
    /// Under [`FrameOrdering::Runs`], slots of the opaque array. Under depth that array is written
    /// nearest first, so interior `i` is in slot `total - 1 - i`.
    pub(crate) interiors: Range<u32>,
    /// Slots of the quad array.
    pub(crate) pieces: Range<u32>,
}

/// The depth of a paint-order number. Later numbers are nearer. 0 gives 1.0, the clear value.
///
/// Two steps of a 16-bit attachment lie between numbers, because Vulkan may round a depth to either
/// neighbouring step.
pub(crate) fn sequence_depth(sequence: u32) -> f32 {
    1.0 - 2.0 * sequence as f32 / DEPTH_STEPS
}

/// Hands out paint-order numbers in draw order. The packer asks per instance and the recorder per
/// batch. Both get the same numbers.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sequencer {
    /// 0 before any was given.
    last: u32,
    /// Whether the last number went to a glyph. Glyph batches in a row share a number, since the
    /// packer cannot see where one ends.
    in_glyphs: bool,
}

impl Sequencer {
    pub(crate) const fn new() -> Self {
        Self {
            last: 0,
            in_glyphs: false,
        }
    }

    /// The number of the next instance, from 1. A glyph shares the number of the glyph before it.
    pub(crate) fn number_for(&mut self, kind: Kind) -> u32 {
        let glyph = kind == Kind::Glyph;
        if !(glyph && self.in_glyphs) {
            self.last = self.last.saturating_add(1);
        }
        self.in_glyphs = glyph;
        self.last
    }

    /// The first number of `batch`, which uses one per instance, or one in all for glyphs.
    pub(crate) fn batch(&mut self, batch: &Batch) -> u32 {
        let first = self.number_for(batch.kind);
        if batch.kind != Kind::Glyph {
            let rest = batch.range.end.saturating_sub(batch.range.start);
            self.last = self.last.saturating_add(rest.saturating_sub(1));
        }
        first
    }
}

/// How a frame keeps paint order under the opaque path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameOrdering {
    /// By the depth test.
    Depth,
    /// By drawing in [`Run`]s, without numbers.
    Runs,
}

/// Depth, unless `scene` needs more than [`MAX_DEPTH_SEQUENCE`] numbers.
pub(crate) fn frame_ordering(scene: &Scene) -> FrameOrdering {
    let mut sequencer = Sequencer::new();
    scene.for_each_batch(|batch| {
        sequencer.batch(&batch);
    });
    if sequencer.last > MAX_DEPTH_SEQUENCE {
        FrameOrdering::Runs
    } else {
        FrameOrdering::Depth
    }
}

/// A quad with an edge farther than this from zero is not cut. Up to here an `f32` is finer than
/// [`INTERIOR_MARGIN_PX`], and an interior fits `u16`.
pub(crate) const MAX_OPAQUE_COORD_PX: f32 = 16_384.0;

/// Extra distance from the border and the corners, in px, for the shader's rounding.
pub(crate) const INTERIOR_MARGIN_PX: f32 = 1.0 / 64.0;

/// A smaller interior is not worth a draw, and the quad stays whole.
pub(crate) const MIN_INTERIOR_PIXELS: u32 = 256;

const HALF_PX: f64 = 0.5;

const MAX_STRIPS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Split {
    /// `None` when the quad is drawn whole. There are then no strips.
    pub(crate) interior: Option<PixelRect>,
    /// The first `strip_count` are in use.
    pub(crate) strips: [PixelRect; MAX_STRIPS],
    pub(crate) strip_count: u8,
}

impl Split {
    const WHOLE: Self = Self {
        interior: None,
        strips: [PixelRect::EMPTY; MAX_STRIPS],
        strip_count: 0,
    };

    /// The strips in use: top, bottom, left, right.
    pub(crate) fn strips(&self) -> &[PixelRect] {
        &self.strips[..usize::from(self.strip_count)]
    }
}

/// Cuts `quad` within `snapped_clip`, its clip after `snap_clip`, and the surface.
///
/// Together the interior and the strips cover every pixel once. The strips reach one pixel past the
/// covered area, because a device snaps vertices to a sub-pixel grid and may cover a pixel more.
/// The quad's own geometry decides what is drawn there.
pub(crate) fn split_quad(quad: &QuadInstance, snapped_clip: PixelRect, surface: Size) -> Split {
    let Some(shape) = Shape::of(quad) else {
        return Split::WHOLE;
    };
    let covered = intersect(snap_clip(quad.bounds, surface), snapped_clip);
    let Some(interior) = shape.interior(covered) else {
        return Split::WHOLE;
    };
    let surface_rect = PixelRect {
        x: 0,
        y: 0,
        w: surface.w,
        h: surface.h,
    };
    let reach = grown_within(covered, intersect(snapped_clip, surface_rect));
    let (strips, strip_count) = strips_around(reach, interior);
    Split {
        interior: Some(interior),
        strips,
        strip_count,
    }
}

/// `quad` with `strip` as its clip. The strip lies inside the snapped clip and its edges are whole,
/// so the shader draws exactly the quad's pixels in it.
pub(crate) fn strip_instance(quad: &QuadInstance, strip: PixelRect) -> QuadInstance {
    let mut piece = *quad;
    piece.clip = [
        strip.x as f32,
        strip.y as f32,
        strip.w as f32,
        strip.h as f32,
    ];
    piece
}

/// The size of a split frame's quad and opaque arrays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PieceCounts {
    /// Strips and whole quads.
    pub(super) quads: u32,
    pub(super) interiors: u32,
}

/// Counts the pieces of the scene's quads without writing them.
pub(super) fn count_pieces(scene: &Scene, surface: Size) -> PieceCounts {
    let mut counts = PieceCounts::default();
    for quad in scene.quad_instances() {
        let cut = split_quad(&quad, snap_clip(quad.clip, surface), surface);
        let pieces = match cut.interior {
            Some(_) => {
                counts.interiors = counts.interiors.saturating_add(1);
                u32::from(cut.strip_count)
            }
            None => 1,
        };
        counts.quads = counts.quads.saturating_add(pieces);
    }
    counts
}

/// How much of a split frame has been packed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Progress {
    quads: u32,
    interiors: u32,
    /// Strips and whole quads.
    pieces: u32,
}

impl Progress {
    pub(crate) fn take(&mut self, cut: &Split) {
        self.quads += 1;
        match cut.interior {
            Some(_) => {
                self.interiors += 1;
                self.pieces += u32::from(cut.strip_count);
            }
            None => self.pieces += 1,
        }
    }
}

/// The pixels each piece of a quad can write. The strips are cut to the quad's extent: their extra
/// pixel would otherwise reach the interior of the next row in a list and end the run. A NaN
/// `reach` counts as the whole clip.
fn kept_pieces(
    cut: &Split,
    snapped_clip: PixelRect,
    reach: Option<Bounds>,
    surface: Size,
) -> ([PixelRect; MAX_STRIPS], usize) {
    let extent = reach.map_or(snapped_clip, |r| extent_of(r, &snapped_clip, surface));
    let mut kept = [PixelRect::EMPTY; MAX_STRIPS];
    let mut len = 0;
    let parts: &[PixelRect] = if cut.interior.is_some() {
        cut.strips()
    } else {
        &[extent]
    };
    for part in parts {
        let reach = intersect(*part, extent);
        if !reach.is_empty() {
            kept[len] = reach;
            len += 1;
        }
    }
    (kept, len)
}

/// Receives the finished runs.
pub(crate) trait RunSink {
    fn run(&mut self, run: Run);
}

impl RunSink for &mut Vec<Run> {
    fn run(&mut self, run: Run) {
        self.push(run);
    }
}

/// Counts the draws of the runs, for the cost model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunCount {
    /// Runs with at least one interior.
    pub(crate) with_interiors: usize,
    /// Runs with at least one strip or whole quad.
    pub(crate) with_pieces: usize,
}

impl RunSink for RunCount {
    fn run(&mut self, run: Run) {
        self.with_interiors += usize::from(!run.interiors.is_empty());
        self.with_pieces += usize::from(!run.pieces.is_empty());
    }
}

/// Groups quads into [`Run`]s.
pub(crate) struct RunBuilder<S> {
    out: S,
    /// Whether depth orders the frame, so that no overlap ends a run.
    by_depth: bool,
    /// `None` between runs.
    start: Option<Progress>,
    /// What the pieces of the open run can write, in `kept[..len]`.
    kept: [PixelRect; MAX_RUN_PIECES],
    len: usize,
}

impl<S: RunSink> RunBuilder<S> {
    /// `out` receives each finished run.
    pub(crate) fn new(out: S, ordering: FrameOrdering) -> Self {
        Self {
            out,
            by_depth: ordering == FrameOrdering::Depth,
            start: None,
            kept: [PixelRect::EMPTY; MAX_RUN_PIECES],
            len: 0,
        }
    }

    pub(crate) fn into_sink(self) -> S {
        self.out
    }

    /// Ends the open run at `at`, if there is one.
    pub(crate) fn close(&mut self, at: Progress) {
        if let Some(start) = self.start.take() {
            self.out.run(Run {
                source: start.quads..at.quads,
                interiors: start.interiors..at.interiors,
                pieces: start.pieces..at.pieces,
            });
        }
        self.len = 0;
    }

    /// Adds the quad at `at`, cut as `cut`. `reach` is what it can cover, `None` for NaN.
    pub(crate) fn quad(
        &mut self,
        at: Progress,
        cut: &Split,
        (snapped, surface): (PixelRect, Size),
        reach: Option<Bounds>,
    ) {
        let (kept, len) = if self.by_depth {
            ([PixelRect::EMPTY; MAX_STRIPS], 0)
        } else {
            kept_pieces(cut, snapped, reach, surface)
        };
        self.admit(at, cut.interior, &kept[..len]);
    }

    /// Ends the run first when `interior` overlaps a kept piece or when `reach` does not fit the
    /// list.
    fn admit(&mut self, at: Progress, interior: Option<PixelRect>, reach: &[PixelRect]) {
        let overlaps = |kept: &PixelRect| interior.is_some_and(|i| !intersect(*kept, i).is_empty());
        let ends =
            self.kept[..self.len].iter().any(overlaps) || self.len + reach.len() > MAX_RUN_PIECES;
        if ends {
            self.close(at);
        }
        self.start.get_or_insert(at);
        self.kept[self.len..self.len + reach.len()].copy_from_slice(reach);
        self.len += reach.len();
    }
}

/// Cuts the quads while the packer writes them.
pub(super) struct Splitter<'r> {
    surface: Size,
    /// The quad drawn last comes first in the opaque array, so the depth test rejects what it
    /// hides.
    front_to_back: bool,
    /// In bytes from the start of the ring.
    opaque_start: u64,
    /// From [`count_pieces`].
    interiors_total: u32,
    /// Where the quads of glass backdrops go, uncut.
    whole: SceneArray,
    at: Progress,
    runs: RunBuilder<&'r mut Vec<Run>>,
}

impl<'r> Splitter<'r> {
    /// `opaque_start` is the byte offset of the opaque array, and `interiors_total` its length.
    /// Empties `runs`.
    pub(super) fn new(
        surface: Size,
        ordering: FrameOrdering,
        (opaque_start, interiors_total): (u64, u32),
        whole: SceneArray,
        runs: &'r mut Vec<Run>,
    ) -> Self {
        runs.clear();
        Self {
            surface,
            front_to_back: ordering == FrameOrdering::Depth,
            opaque_start,
            interiors_total,
            whole,
            at: Progress::default(),
            runs: RunBuilder::new(runs, ordering),
        }
    }

    /// Another kind follows, which ends the open run.
    pub(super) fn other_kind(&mut self) {
        self.runs.close(self.at);
    }

    /// Ends the last run.
    pub(super) fn finish(&mut self) {
        self.other_kind();
    }

    /// Writes the pieces of `quad`, each with `number`: the interior into the opaque array and the
    /// rest at `*quad_at`. A quad that a glass backdrop draws is also written whole.
    pub(super) fn quad(
        &mut self,
        quad: &QuadInstance,
        clip: Rect,
        reach: Option<Bounds>,
        number: u32,
        quad_at: &mut u64,
        write: &mut impl FnMut(u64, &[u8]),
    ) {
        if let Some(at) = self.whole.quad_slot(self.at.quads) {
            write(at, bytemuck::bytes_of(quad));
        }
        let snapped = snap_clip(clip.to_array(), self.surface);
        let cut = split_quad(quad, snapped, self.surface);
        self.runs
            .quad(self.at, &cut, (snapped, self.surface), reach);
        match cut.interior {
            Some(interior) => {
                self.put_interior(interior, quad.fill, number, write);
                for strip in cut.strips() {
                    put_piece(strip_instance(quad, *strip), number, quad_at, write);
                }
            }
            None => put_piece(*quad, number, quad_at, write),
        }
        self.at.take(&cut);
    }

    fn put_interior(
        &mut self,
        interior: PixelRect,
        fill: [f32; 4],
        number: u32,
        write: &mut impl FnMut(u64, &[u8]),
    ) {
        let slot = if self.front_to_back {
            self.interiors_total.saturating_sub(self.at.interiors + 1)
        } else {
            self.at.interiors
        };
        let to_u16 = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        let rect = [interior.x, interior.y, interior.w, interior.h].map(to_u16);
        let instance = OpaqueInstance::new(rect, fill, number);
        let at = self.opaque_start + u64::from(slot) * size_of::<OpaqueInstance>() as u64;
        write(at, bytemuck::bytes_of(&instance));
    }
}

/// Writes a strip or a whole quad at `*quad_at` and moves that on.
fn put_piece(
    mut piece: QuadInstance,
    number: u32,
    quad_at: &mut u64,
    write: &mut impl FnMut(u64, &[u8]),
) {
    piece.sequence = number;
    write(*quad_at, bytemuck::bytes_of(&piece));
    *quad_at += size_of::<QuadInstance>() as u64;
}

/// A quad that can be cut, in `f64` so that sums are exact.
struct Shape {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    /// A negative width counts as 0.
    border: f64,
    /// The largest radius, limited to half the shorter side.
    corner: f64,
}

impl Shape {
    /// `None` unless the quad has an opaque fill, an opaque border or none, a positive size, edges
    /// within [`MAX_OPAQUE_COORD_PX`], and valid radii.
    fn of(quad: &QuadInstance) -> Option<Self> {
        let opaque = quad.fill[3] == 1.0 && (quad.border_width == 0.0 || quad.border[3] == 1.0);
        let [x, y, w, h] = quad.bounds.map(f64::from);
        let (right, bottom) = (x + w, y + h);
        let limit = f64::from(MAX_OPAQUE_COORD_PX);
        // Every comparison is false for NaN.
        let in_range = [x, y, right, bottom].iter().all(|edge| edge.abs() <= limit);
        let sized = w > 0.0 && h > 0.0;
        let border = f64::from(quad.border_width);
        let radii_valid = quad.radii.iter().all(|radius| *radius >= 0.0);
        if !(opaque && in_range && sized && border.is_finite() && radii_valid) {
            return None;
        }
        let half_short_side = w.min(h) * HALF_PX;
        let corner = quad
            .radii
            .iter()
            .map(|radius| f64::from(*radius).min(half_short_side))
            .fold(0.0, f64::max);
        Some(Self {
            left: x,
            top: y,
            right,
            bottom,
            border: border.max(0.0),
            corner,
        })
    }

    /// The larger of two bands that avoid the corners, one over the full width and one over the
    /// full height. `None` when it has fewer than [`MIN_INTERIOR_PIXELS`]. The half pixel is the
    /// distance from a pixel's edge to its centre.
    fn interior(&self, covered: PixelRect) -> Option<PixelRect> {
        let beside_corners = (self.corner - HALF_PX).max(self.border);
        let full_width = self.band(self.border, beside_corners, covered);
        let full_height = self.band(beside_corners, self.border, covered);
        let best = if area(full_height) > area(full_width) {
            full_height
        } else {
            full_width
        };
        (area(best) >= u64::from(MIN_INTERIOR_PIXELS)).then_some(best)
    }

    /// The whole pixels at least the inset and the margin inside the sides.
    fn band(&self, inset_x: f64, inset_y: f64, covered: PixelRect) -> PixelRect {
        let margin = f64::from(INTERIOR_MARGIN_PX);
        let columns = whole_pixels(
            self.left + inset_x + margin,
            self.right - inset_x - margin,
            covered.columns(),
        );
        let rows = whole_pixels(
            self.top + inset_y + margin,
            self.bottom - inset_y - margin,
            covered.rows(),
        );
        if columns.is_empty() || rows.is_empty() {
            return PixelRect::EMPTY;
        }
        PixelRect {
            x: columns.start,
            y: rows.start,
            w: columns.end - columns.start,
            h: rows.end - rows.start,
        }
    }
}

/// The pixels from `ceil(first)` to `floor(last)`, end excluded, within `limit`.
fn whole_pixels(first: f64, last: f64, limit: Range<u32>) -> Range<u32> {
    let (low, high) = (f64::from(limit.start), f64::from(limit.end));
    // In range of `u32` after the clamp.
    let start = first.ceil().clamp(low, high) as u32;
    let end = last.floor().clamp(low, high) as u32;
    start..end.max(start)
}

/// `covered` grown by one pixel on every side, within `limit`.
fn grown_within(covered: PixelRect, limit: PixelRect) -> PixelRect {
    let first_x = covered.x.saturating_sub(1);
    let first_y = covered.y.saturating_sub(1);
    intersect(
        PixelRect {
            x: first_x,
            y: first_y,
            w: covered.x + covered.w + 1 - first_x,
            h: covered.y + covered.h + 1 - first_y,
        },
        limit,
    )
}

/// `reach` without `interior`: top and bottom at the full width, then left and right. Empty strips
/// are left out.
fn strips_around(reach: PixelRect, interior: PixelRect) -> ([PixelRect; MAX_STRIPS], u8) {
    let (reach_right, reach_bottom) = (reach.x + reach.w, reach.y + reach.h);
    let (interior_right, interior_bottom) = (interior.x + interior.w, interior.y + interior.h);
    let candidates = [
        PixelRect {
            h: interior.y - reach.y,
            ..reach
        },
        PixelRect {
            y: interior_bottom,
            h: reach_bottom - interior_bottom,
            ..reach
        },
        PixelRect {
            x: reach.x,
            y: interior.y,
            w: interior.x - reach.x,
            h: interior.h,
        },
        PixelRect {
            x: interior_right,
            y: interior.y,
            w: reach_right - interior_right,
            h: interior.h,
        },
    ];
    let mut strips = [PixelRect::EMPTY; MAX_STRIPS];
    let mut count = 0;
    for candidate in candidates.into_iter().filter(|c| area(*c) > 0) {
        strips[count] = candidate;
        count += 1;
    }
    (strips, count as u8)
}

#[cfg(test)]
mod tests;
