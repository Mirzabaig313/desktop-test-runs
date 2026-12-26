//! Interiors and strips: how an opaque quad is cut into a flat rectangle and up to four
//! pieces the quad shader draws.
//!
//! **The rule.** [`split_quad`] qualifies a quad when all of these hold, and gives it no
//! interior otherwise (the caller draws the instance as it is):
//!
//! - its fill alpha is 255 (the instance's `fill[3]` is exactly 1.0, which is what 255 gives);
//! - its border alpha is 255 or its border width is 0;
//! - its width and height are positive, and its left, top, right and bottom edges lie within
//!   [`MAX_OPAQUE_COORD_PX`] of zero, so an `f32` resolves far finer than
//!   [`INTERIOR_MARGIN_PX`];
//! - its radii are not negative or NaN (an infinite radius is limited to half the shorter
//!   side, as the shader limits it) and its border width is finite. A negative border width
//!   leaves `inner` at 1 wherever `outer` is 1, so it counts as 0 for the interior.
//!
//! **The interior.** With `m` = [`INTERIOR_MARGIN_PX`] and `bw` the border width, the
//! columns run from `ceil(x0 + bw + m)` to `floor(x1 - bw - m)` (end excluded), and the rows
//! the same on `y`. With a radius, `r` is the largest of the four, each limited to half the
//! shorter side. The shader's distance equals the box distance wherever the pixel is not in a
//! corner square (`|local| > half_size - r` on both axes), so two bands avoid the corners: the
//! one inset by `bw` in columns and by `max(bw, r - 1/2)` in rows (full width), and the one
//! inset the other way round (full height). Each band is intersected with the quad's covered
//! pixels, which lie inside the snapped clip and the surface, so the rectangle is never
//! negative and fits `[u16; 4]` (the coordinate limit keeps it below 16,385). The larger band
//! by pixel count after that intersection is the interior; a tie is the full-width band. An
//! interior under [`MIN_INTERIOR_PIXELS`] is dropped and the quad draws whole.
//!
//! **Why the interior equals the quad shader's output.** In the quad shader (design
//! section 4.1) a pixel with `d + max(bw, 0) <= -0.5` has `outer = inner = 1`, so the output
//! is `fill * 1 + border * 0 = fill`, and with alpha 1 the blend gives `src`.
//!
//! In a band, `d` is the box distance. A pixel's square lies at least `bw + m` inside the
//! sides of the band, so its centre lies a further 1/2 px in; that half pixel is where the
//! `r - 1/2` comes from. On the inset axis of the corner the centre is at least
//! `max(bw + 1/2, r) + m` inside, so that component of `q = |local| - half_size + r` is at
//! most `-m`, the corner term of the shader's distance is inactive, and `d` is
//! `max(|local.x| - half_size.x, |local.y| - half_size.y)`. On the other axis the centre is
//! at least `bw + 1/2 + m` inside. So `d + bw <= -1/2 - m` at every pixel of the band.
//!
//! The shader computes `d` in `f32`. The longest path is a pixel of the full-width band with
//! `q.x` positive: the centre (one rounding), the pixel centre less the centre (one),
//! `|local| - half_size` (one), `+ r` (one), `length(vec2(q.x, 0))`, `- r` (one) and
//! `d + bw` (one). Those six roundings are at most 1/2,048 px each (half a unit in the last
//! place below 16,384). Vulkan does not require `length` or `sqrt` to be correctly rounded
//! (a GPU takes `sqrt` from `1 / inversesqrt`, a few units in the last place), so the bound
//! allows 5 units of 1/1,024 px for `length`. The worst case is about 1/128 px, half the
//! margin of 1/64 px, so rounding cannot move `d` across -0.5 for a pixel claimed as interior.
//!
//! The tests evaluate the replica of the shader at every claimed pixel of the fuzzed scenes,
//! of quads at the far end of the range, and of quads whose band edges lie on the bound
//! (`interior_pixels_have_full_coverage`, `band_edges_on_the_bound_stay_full`), and assert
//! `outer == 1.0 && inner == 1.0` exactly. The replica's `sqrt` is correctly rounded, so no
//! CPU test sees a GPU's `length` error and none tells a margin of 1/1,024 from one of 1/64:
//! the size of the margin rests on the bound above.
//!
//! **The strips.** The covered pixels (those whose centre the quad's rectangle holds, which
//! is `snap_clip` of the bounds) within the snapped clip are the area to tile. The strips
//! are that area grown by one pixel on every side, held to the snapped clip and the surface,
//! less the interior: up to four rectangles, top and bottom at the full width, then left and
//! right at the interior's rows. Every covered pixel is in exactly one piece and no two
//! pieces overlap.
//!
//! The growth is for the device. It snaps vertices to a sub-pixel grid, so a left or top
//! edge at `n + 1/2 + e` with `e` below one grid step (1/512 with 8 sub-pixel bits; Vulkan
//! requires at least 4, a step of 1/32) lands on the centre of pixel `n` and the top-left
//! rule covers it, at about half coverage. The one-pixel growth covers any snap under half
//! a pixel. That pixel is outside the covered area,
//! and the unsplit quad draws it, so a strip cut at the covered area would lose it. With the
//! growth the quad's own geometry decides its edge pixels, and a pixel it does not cover
//! costs no fragment. The host reference computes with the exact edge and cannot see this.
//! A side where the interior meets the covered area still gets a strip for the same reason.
//!
//! **How a strip reaches the shader.** [`strip_instance`] copies the instance and writes the
//! strip's rectangle into its clip field. A strip lies inside the snapped clip already, and
//! the integer edges of a clip snap to themselves (`clip/mod.rs`), so the clamped quad shader
//! draws the quad's own pixels that fall in the strip.
//!
//! **Sequence numbers and depth.** The opaque path keeps paint order by depth: an interior
//! writes its depth, and every later draw tests against it. The depth buffer is cleared to
//! 1.0 and the test is LESS, so a later primitive must be nearer. Primitives are numbered from
//! 1 in paint order (the scene's draw order, layer by layer, not the order of the per-kind
//! arrays), and [`sequence_depth`] turns a number into `1 - 2 * number / 65,535`. Two numbers
//! are two units of a 16-bit depth attachment apart. Vulkan converts a float depth `d` to the
//! attachment as `convertFloatToUint(d * 65,535)`, which returns one of the two nearest
//! integers (rounding to the nearest is the usual rule, not a guarantee, and an exact integer
//! maps to itself). Each number's target, `65,535 - 2 * number`, is an exact step and the
//! float error is far below one step, so under round-to-nearest, or any rule that rounds every
//! value the same way (floor or ceil), the stored values fall strictly with the number and no
//! two numbers store one value. Under round-to-nearest the last number,
//! [`MAX_DEPTH_SEQUENCE`], stores one unit above 0; under floor it stores 0, which does not
//! change the order. Number 0 is depth 1.0, the clear value, which no draw passes, so 0 is
//! never given.
//!
//! A shadow, a glass surface (as its fallback quad), a quad, a line and a colour glyph each take
//! one number, written into the spare
//! bytes of its instance ([`crate::instances::sequence_offset`]); a quad's interior and strips
//! share the quad's number, because strips are copies of its instance and the interior takes
//! its number. A grey glyph has no spare bytes, and a glyph batch never needs ordering against
//! itself (nothing writes depth in the pass that draws it), so a batch of glyphs takes one
//! number of its own, reserved for `sequence_base` in the push constants, which the recorder
//! pushes once for each grey glyph batch of a depth frame's pass B. Glyph batches that follow one
//! another with no
//! numbered primitive between them share one number: the packer sees instances, not batch
//! boundaries, and nothing between them could be ordered against either. [`Sequencer`] is the
//! one rule for both the packer and the recorder.
//!
//! A frame whose highest number passes [`MAX_DEPTH_SEQUENCE`] cannot be ordered by depth:
//! [`frame_ordering`] answers [`FrameOrdering::Runs`], the backend packs the frame without
//! numbers and counts one [`WARN_DEPTH_SEQUENCE_FULL`]. Such a frame is split in runs and drawn
//! in the colour-only pass, as a device without depth draws every frame. Numbers are written
//! only when [`opaque_path_choice`] says so; with it off
//! the packer writes the instances as it always did, and every number is 0.
//!
//! **Runs, for a device without depth.** Painter's order puts an earlier quad's strips under a
//! later quad's interior, and a run keeps that order without depth: the interiors of its
//! quads are drawn first, in paint order, then its strips and whole quads, in paint order. That
//! is the painter's order only when no piece drawn in the second half lies under an interior
//! drawn in the first half and is meant to be above it: an interior of a later quad must not
//! overlap a piece of an earlier quad of the run. A [`RunBuilder`] keeps those pieces in a
//! fixed list of [`MAX_RUN_PIECES`] rectangles and tests each new interior against it before
//! the quad's own pieces join. On an overlap, or when the quad's pieces do not fit the list,
//! the run ends and the quad starts the next one. A piece enters the list as the pixels it can
//! write, which is the piece's rectangle cut to the quad's own extent (its bounds snapped out
//! to whole pixels, within its snapped clip: every pixel a device can cover, whatever the
//! sub-pixel snap), not the whole rectangle: the one-pixel growth of the strips is room for
//! the snap, and a row's strip then does not reach the next row's interior at any scroll
//! offset. A quad with no interior is drawn whole, in the second half, so its extent enters
//! the list the same way: a scrim drawn under a later panel must not be drawn over the panel's
//! interior. A run never spans a batch of another kind: any instance of another kind between
//! two quads ends it, and the walk gives the quads of one batch back to back.
//!
//! **The split packer.** [`Splitter`] cuts the quads as the packer writes them
//! ([`crate::pack::pack_split`]): the strips, or the whole quad, go to the quad array in
//! paint order, in place of the quad; the interior goes to the opaque array, back to front of
//! the paint order with depth ([`FrameOrdering::Depth`], so the nearest comes first and depth
//! LESS rejects what is behind it) and in paint order in runs. [`count_pieces`] counts the
//! pieces first, so the packer checks the whole split frame against the ring's slice before it
//! writes: a frame that does not fit is packed unsplit and flagged `split_skipped` (the
//! warning is [`WARN_OPAQUE_SPLIT_SKIPPED`]), and `fit` never drops a strip and keeps its
//! interior. Under depth no overlap can end a run, since depth orders the pieces; the runs are
//! still written, ended by another kind alone, because they map each scene quad to its pieces
//! in the quad array (a quad leaves from none to four pieces).
//!
//! The functions are pure and allocate nothing: a [`Split`] holds its four strips inline, the
//! run list is the caller's `Vec`, which keeps its room from frame to frame.

use std::ops::Range;

use crate::clip::{PixelRect, snap_clip};
use crate::damage::extent_of;
use crate::geometry::{Rect, Size};
use crate::instances::{OpaqueInstance, QuadInstance};
use crate::pack::SceneArray;
use crate::renderer_config::{OpaquePathPlan, RendererConfig};
use crate::scene::{Batch, Bounds, Kind, Scene};

/// The highest paint-order number a frame drawn with depth may use. Numbers are two units of a
/// 16-bit depth attachment apart (see the module doc), so half of its 65,535 steps, less one
/// for the number 0, which is the clear value.
pub(crate) const MAX_DEPTH_SEQUENCE: u32 = 32_767;

/// The steps of a 16-bit unsigned normalised depth attachment.
const DEPTH_STEPS: f32 = 65_535.0;

/// The warning counted for each frame whose numbers pass [`MAX_DEPTH_SEQUENCE`].
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const WARN_DEPTH_SEQUENCE_FULL: &str = "DepthSequenceFull";

/// Whether the config chooses the opaque path: the stage is on, with stage 1 and stage 0b
/// ([`RendererConfig::opaque_path_plan`]). The packer's numbering and splitting and the backend's
/// pipelines all read this one answer, so the three are on together or not at all.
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

/// The most pieces a run keeps to test a new interior against: the strips of its quads and the
/// extents of its whole quads.
pub(crate) const MAX_RUN_PIECES: usize = 64;

/// The warning for a frame [`crate::pack::pack_split`] packed unsplit because the split frame
/// did not fit its slice (`Packed::split_skipped`). The backend counts it.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const WARN_OPAQUE_SPLIT_SKIPPED: &str = "OpaqueSplitSkipped";

/// A run: consecutive quads with nothing of another kind between them, which a frame ordered
/// by [`FrameOrdering::Runs`] draws as their interiors, then their pieces, and ends where the
/// module doc says. Under [`FrameOrdering::Depth`] a run is only a group of such quads, ended
/// by another kind and never by an overlap; the runs map each scene quad to its pieces.
///
/// The three ranges count in paint order and partition the frame: the runs, in order, cover
/// every scene quad, interior and piece once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// The scene quads (indices into the scene's quad array) the run covers.
    pub(crate) source: Range<u32>,
    /// The run's interiors by paint order. Under runs they are slots of the opaque array; under
    /// depth the array is written nearest first, so slot `i` holds paint-order interior
    /// `total - 1 - i`.
    pub(crate) interiors: Range<u32>,
    /// The run's strips and whole quads, in slots of the quad array.
    pub(crate) pieces: Range<u32>,
}

/// The depth of paint-order number `sequence`: 1.0 for 0, two steps of a 16-bit attachment
/// less for each number after, so a later number is nearer.
pub(crate) fn sequence_depth(sequence: u32) -> f32 {
    1.0 - 2.0 * sequence as f32 / DEPTH_STEPS
}

/// Hands out paint-order numbers in the scene's draw order. The packer asks for each
/// instance's number as it writes it, and the recorder for each batch's first number; both walk
/// the same order, so they agree.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sequencer {
    /// The highest number given, 0 before any.
    last: u32,
    /// The last instance or batch given a number was a glyph's: glyph batches that follow one
    /// another share its number, because nothing between them has a number of its own (the
    /// packer sees instances, not batch boundaries, so it cannot tell them apart).
    in_glyphs: bool,
}

impl Sequencer {
    /// A sequencer that has given no number.
    pub(crate) const fn new() -> Self {
        Self {
            last: 0,
            in_glyphs: false,
        }
    }

    /// The number of the next instance of `kind`: 1 first, then 2, and so on. A glyph takes the
    /// number of its batch, a new one when the instance before it was not a glyph's.
    pub(crate) fn number_for(&mut self, kind: Kind) -> u32 {
        let glyph = kind == Kind::Glyph;
        if !(glyph && self.in_glyphs) {
            self.last = self.last.saturating_add(1);
        }
        self.in_glyphs = glyph;
        self.last
    }

    /// The first number of `batch`, in draw order. A batch of a kind with numbers in its
    /// instances uses one for each instance; a glyph batch uses one for the batch, none when
    /// it follows another glyph batch.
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
    /// Every number fits [`MAX_DEPTH_SEQUENCE`]: depth keeps the order.
    Depth,
    /// Some number passes it: depth cannot order the frame, which is packed without numbers
    /// and counted, and split in runs.
    Runs,
}

/// How `scene` keeps its order: with depth when its highest number, a glyph batch's included,
/// is within [`MAX_DEPTH_SEQUENCE`]. Walks the batches and allocates nothing.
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

/// The largest coordinate, in px, that a quad's edges may reach and still get an interior.
/// Within it an `f32` resolves finer than [`INTERIOR_MARGIN_PX`], and an interior fits `u16`.
/// A quad past it draws whole.
pub(crate) const MAX_OPAQUE_COORD_PX: f32 = 16_384.0;

/// How far inside every side, in px, a pixel's centre must lie beyond the border and the
/// corner radius to count as interior: the room for the shader's rounding.
pub(crate) const INTERIOR_MARGIN_PX: f32 = 1.0 / 64.0;

/// The fewest pixels an interior may hold. A smaller one is dropped and the quad draws whole
/// (Arm's rule of thumb for small opaque regions, design section 3).
pub(crate) const MIN_INTERIOR_PIXELS: u32 = 256;

/// Half a pixel: the pixel's centre is its corner plus this.
const HALF_PX: f64 = 0.5;

/// The most strips a quad leaves: top, bottom, left and right.
const MAX_STRIPS: usize = 4;

/// A quad cut into its interior and its strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Split {
    /// The flat rectangle, or `None` when the quad draws whole: `strip_count` is then 0 and
    /// the caller draws the original instance unchanged.
    pub(crate) interior: Option<PixelRect>,
    /// The strips in their first `strip_count` slots; the rest are [`PixelRect::EMPTY`].
    pub(crate) strips: [PixelRect; MAX_STRIPS],
    /// How many of `strips` are in use.
    pub(crate) strip_count: u8,
}

impl Split {
    /// The quad draws whole.
    const WHOLE: Self = Self {
        interior: None,
        strips: [PixelRect::EMPTY; MAX_STRIPS],
        strip_count: 0,
    };

    /// The strips in use, top, bottom, left, then right.
    pub(crate) fn strips(&self) -> &[PixelRect] {
        &self.strips[..usize::from(self.strip_count)]
    }
}

/// `quad` cut into an interior and strips, within `snapped_clip` (the quad's clip through
/// `snap_clip`) and the surface. The module doc has the rule.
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

/// `quad` with its clip field replaced by `strip`, so the clamped quad shader draws only the
/// quad's own pixels within the strip. `strip` comes from a [`Split`], which keeps it inside
/// the snapped clip.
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

/// How many instances a split frame has in the quad array (strips and whole quads) and in the
/// opaque array (interiors).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PieceCounts {
    /// Strips and whole quads.
    pub(super) quads: u32,
    /// Interiors.
    pub(super) interiors: u32,
}

/// The pieces `scene`'s quads are cut into on `surface`, counted without writing. Allocates
/// nothing; the order of the quads does not matter to a count.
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

/// How far a split frame's packing has got.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Progress {
    /// Scene quads taken.
    quads: u32,
    /// Interiors written.
    interiors: u32,
    /// Strips and whole quads written.
    pieces: u32,
}

impl Progress {
    /// Takes one quad, cut as `cut`: its interior, if it has one, and its strips, or the quad
    /// whole.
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

/// The pixels the pieces of a quad can write, which a run keeps: each strip of `cut` cut to the
/// quad's extent (`reach`, the bounds it can cover, snapped out to whole pixels within
/// `snapped_clip`), or the extent itself for a quad drawn whole; none that holds no pixel. A
/// NaN `reach` has no extent: the whole clip is what the quad can write.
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

/// Where a [`RunBuilder`] puts the runs it closes: the packer's list, or a counter that keeps
/// none (the cost model).
pub(crate) trait RunSink {
    /// Takes the run that just ended.
    fn run(&mut self, run: Run);
}

impl RunSink for &mut Vec<Run> {
    fn run(&mut self, run: Run) {
        self.push(run);
    }
}

/// Counts the runs that draw something, and allocates nothing: a run with interiors is one
/// draw of them in a frame drawn in runs, and a run with pieces is one draw of them.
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

/// The run being built: what the list of kept pieces holds, and where the run began.
pub(crate) struct RunBuilder<S> {
    out: S,
    /// Depth orders the frame, so no overlap can end a run: the splitter keeps no piece in the
    /// list, and a run is the quads between two instances of another kind.
    by_depth: bool,
    /// Where the open run began; `None` between runs.
    start: Option<Progress>,
    /// The pieces of the open run that an interior must not overlap, in `kept[..len]`.
    kept: [PixelRect; MAX_RUN_PIECES],
    len: usize,
}

impl<S: RunSink> RunBuilder<S> {
    /// A builder with no open run that gives each closed run to `out`; `ordering` is the
    /// frame's.
    pub(crate) fn new(out: S, ordering: FrameOrdering) -> Self {
        Self {
            out,
            by_depth: ordering == FrameOrdering::Depth,
            start: None,
            kept: [PixelRect::EMPTY; MAX_RUN_PIECES],
            len: 0,
        }
    }

    /// The sink, for a caller that counts what it closed.
    pub(crate) fn into_sink(self) -> S {
        self.out
    }

    /// Ends the open run, if any, at `at`.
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

    /// Takes the quad that begins at `at`, cut as `cut` within `snapped` on `surface`, whose
    /// pieces can write `reach` (`None` for a NaN): the packer's and the cost model's one rule
    /// for where a run ends.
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

    /// Takes the quad that begins at `at`, whose interior is `interior` and whose pieces can
    /// write `reach`: ends the run first when the interior overlaps a kept piece or the
    /// pieces do not fit the list, then keeps the pieces.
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

/// Cuts a frame's quads as the packer writes them, in the scene's draw order. See the module
/// doc.
pub(super) struct Splitter<'r> {
    surface: Size,
    /// The opaque array is written back to front of the paint order: the quad drawn last is
    /// the first in the array.
    front_to_back: bool,
    /// The opaque array's first byte in the ring.
    opaque_start: u64,
    /// How many interiors the frame has, from [`count_pieces`].
    interiors_total: u32,
    /// Where the quads that a glass backdrop draws go whole.
    whole: SceneArray,
    at: Progress,
    runs: RunBuilder<&'r mut Vec<Run>>,
}

impl<'r> Splitter<'r> {
    /// A splitter for a frame of `interiors_total` interiors whose opaque array starts at
    /// `opaque_start`, which writes the quads of `whole` uncut too. It writes the frame's runs into `runs` (emptied first), whatever the
    /// ordering: under [`FrameOrdering::Runs`] they are what the frame is drawn by, under
    /// [`FrameOrdering::Depth`] they only map each scene quad to its pieces.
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

    /// An instance of another kind is next: the open run ends, since a run never spans a
    /// batch of another kind.
    pub(super) fn other_kind(&mut self) {
        self.runs.close(self.at);
    }

    /// The walk is over: the last run ends.
    pub(super) fn finish(&mut self) {
        self.other_kind();
    }

    /// Cuts `quad`, pushed under `clip` with the bounds `reach`, and writes its pieces: the
    /// interior to the opaque array, the strips (or the quad whole) at `*quad_at` in the quad
    /// array, each carrying `number`. A quad that a glass backdrop draws is written whole beside them.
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

    /// Writes an interior into its slot of the opaque array.
    fn put_interior(
        &mut self,
        interior: PixelRect,
        fill: [f32; 4],
        number: u32,
        write: &mut impl FnMut(u64, &[u8]),
    ) {
        let slot = if self.front_to_back {
            // The count came from the same cut of the same scene, so the slot exists.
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

/// Writes a strip, or a whole quad, at `*quad_at` and moves it past.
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

/// The geometry of a qualifying quad, in `f64` so the sums below are exact.
struct Shape {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    /// The border width; a negative width counts as 0.
    border: f64,
    /// The largest radius, each limited to half the shorter side.
    corner: f64,
}

impl Shape {
    /// The shape of `quad`, or `None` when the rule refuses it.
    fn of(quad: &QuadInstance) -> Option<Self> {
        let opaque = quad.fill[3] == 1.0 && (quad.border_width == 0.0 || quad.border[3] == 1.0);
        let [x, y, w, h] = quad.bounds.map(f64::from);
        let (right, bottom) = (x + w, y + h);
        let limit = f64::from(MAX_OPAQUE_COORD_PX);
        // Every comparison is false for NaN, so NaN is refused here.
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

    /// The larger of the two bands that avoid the corners, within `covered`, when it holds
    /// at least [`MIN_INTERIOR_PIXELS`].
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

    /// The whole pixels at least `inset_x` and `inset_y` plus the margin inside the sides,
    /// within `covered`.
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

/// The pixels from `ceil(first)` to `floor(last)` (end excluded), held to `limit`.
fn whole_pixels(first: f64, last: f64, limit: Range<u32>) -> Range<u32> {
    let (low, high) = (f64::from(limit.start), f64::from(limit.end));
    // The clamp keeps both values inside `u32`, and a float to integer `as` is exact there.
    let start = first.ceil().clamp(low, high) as u32;
    let end = last.floor().clamp(low, high) as u32;
    start..end.max(start)
}

fn area(rect: PixelRect) -> u64 {
    u64::from(rect.w) * u64::from(rect.h)
}

/// The pixels both rectangles hold; [`PixelRect::EMPTY`] when they share none.
fn intersect(a: PixelRect, b: PixelRect) -> PixelRect {
    let columns = a.columns().start.max(b.columns().start)..a.columns().end.min(b.columns().end);
    let rows = a.rows().start.max(b.rows().start)..a.rows().end.min(b.rows().end);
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

/// `covered` one pixel larger on every side, held to `limit` (the snapped clip within the
/// surface). The grown rows and columns are outside `covered`: the quad's own geometry
/// decides whether a pixel there is drawn.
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

/// `reach` less `interior`, which lies inside it: top and bottom at the full width, then
/// left and right at the interior's rows, each only when it holds a pixel.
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
