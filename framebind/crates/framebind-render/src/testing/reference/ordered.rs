//! The opaque path's frame drawn from the packer's own output, in the two orderings that keep
//! paint order: with depth, and in runs.
//!
//! [`render_ordered`](super::render_ordered) is the public face of this module. `render_ordered`
//! here packs the scene with `pack_split` into a byte buffer, reads the instance
//! arrays back as the GPU would (the quad array holds strips and whole quads, the opaque array
//! the interiors), and draws them:
//!
//! - **Depth.** Pass A draws the opaque array, in its order (nearest first), with the depth test
//!   LESS and a depth write, blending off. Pass B draws every other instance in paint order with
//!   the test and no write. A primitive's depth is its paint-order number's
//!   (`pack::opaque::sequence_depth`); an instance of a kind that carries a number reads the one
//!   the packer wrote, and a glyph batch takes the one [`Sequencer`] gives its batch.
//! - **Runs.** Each run draws its interiors in paint order, blending off, then its strips and
//!   whole quads. No depth is used, and nothing is hidden.
//!
//! Both equal the stage before's painter's order (`render_clamped`) byte for byte; the tests and
//! the fuzzer hold them to it. The frame goes through the clamped routing: a strip is a quad with
//! its clip replaced by the strip's rectangle.
//!
//! **What is checked about the numbers.** Before a frame is drawn, the numbers the packer wrote
//! are compared with what [`Sequencer`] gives, so the packer, the recorder and the reference keep
//! one rule. The scene's batches are walked with a sequencer, and each scene quad is cut with
//! `split_quad` to know its pieces. Every shadow, glass fallback, line and colour glyph carries
//! its batch's first number plus its place in the batch. Every piece of the quad array carries
//! the number of the quad it was cut from, and the pieces and interiors of each run are exactly
//! those of the run's quads (the run list's ranges are compared with the cut). Under depth the
//! opaque array holds the interiors' numbers, nearest first (strictly falling, since the quads'
//! numbers are unique and the comparison is exact), each with its quad's rectangle. In runs every
//! number is 0. A glyph batch has no number in its instances: its depth is the
//! sequencer's for the batch. Any difference panics.
//!
//! **What is modelled and what is not.** Pass B's depth is taken from `sequence_depth`, the value
//! the depth-writing variants of the shaders write; the variants' own replicas are checked
//! against it in `tests/depth_shader.rs`. The depth attachment is a D16 with the conversion
//! modelled as one of three roundings ([`DepthRounding`]). A GPU's early or late test, tile
//! memory and the rasteriser's depth interpolation are not modelled: every vertex of a primitive
//! has one depth, so its interpolated depth is that value.

use std::mem::size_of;
use std::ops::Range;

use bytemuck::Pod;

use super::depth_buffer::{DepthRounding, DepthTest};
use super::image::Image;
use super::raster::for_each_covered;
use super::shaders::{opaque_fs_main, opaque_vs_main};
use super::target::Target;
use super::{ReferenceAtlases, clamped, clear_pixel, rect_of};
use crate::clip::snap_clip;
use crate::color::Rgba;
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::instances::{OpaqueInstance, QuadInstance};
use crate::pack::opaque::{
    FrameOrdering, Run, Sequencer, Split, frame_ordering, sequence_depth, split_quad,
};
use crate::pack::{OPAQUE_ARRAY, Ring, SplitFrame, pack_split};
use crate::scene::{Batch, Kind, Scene, kind_index};
use crate::testing::InstanceData;

/// The ring the frame is packed into: so large that no frame is cut. The buffer behind it grows
/// with what the packer writes, so a small frame costs a small buffer.
const RING_BYTES: u64 = 1 << 32;

/// The message of the panic for a depth frame that needs more paint-order numbers than
/// `MAX_DEPTH_SEQUENCE` (32,767), which the public `render_ordered` documents.
const DEPTH_SEQUENCE_PANIC: &str =
    "a frame past MAX_DEPTH_SEQUENCE numbers cannot be ordered by depth";

/// A frame drawn in one of the two orderings.
pub(super) struct Ordered {
    /// The surface after the frame.
    pub(super) image: Image,
    /// The pass B fragments the depth test rejects, because an interior of the same or a later
    /// number is stored at their pixel: the work the opaque path does not shade. It counts
    /// writes, not pixels (three primitives under one interior pixel count 3), one for each
    /// fragment the shader runs, so a write with zero alpha or zero coverage counts. A fragment
    /// the clip-tested line shader discards (`outside_clip`) is neither hidden nor passed.
    /// Only depth's pass A hides anything: zero in runs. A later opaque quad too small for an
    /// interior, a strip and a translucent quad hide nothing here, though stage 0's
    /// `Rendered::hidden_writes` counts the writes they cover.
    pub(super) hidden_under_interiors: u64,
    /// The pass B fragments the depth test passes, counted as `hidden_under_interiors` is: the
    /// number a precise occlusion query around pass B returns (a query counts samples that pass;
    /// `hidden_under_interiors` is what it does not count). Zero in runs.
    pub(super) pass_b_passed: u64,
    /// The pass A writes that passed over a pixel an earlier pass A write had stored. Zero when
    /// the opaque array is front to back: the nearest interior writes first and the rest fail.
    #[cfg(test)]
    pub(super) pass_a_overwrites: u64,
    /// How many interiors the frame has.
    #[cfg(test)]
    pub(super) interiors: usize,
    /// How many runs the packer made.
    #[cfg(test)]
    pub(super) runs: usize,
    /// How many of those runs reach past the end of the quad batch they begin in, into the next
    /// quad batch.
    #[cfg(test)]
    pub(super) spanning_runs: usize,
}

/// How a frame keeps paint order under the opaque path: [`render_ordered`](super::render_ordered)
/// draws it either way, and both draw the stage before's image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpaqueOrdering {
    /// Pass A draws the interiors nearest first with a depth test and write; pass B draws every
    /// other instance in paint order with the test and no write. A fragment under a later
    /// interior is rejected, so [`OpaqueRendered::hidden_under_interiors`] counts it.
    Depth,
    /// Each run of quads draws its interiors, then its strips and whole quads, in paint order,
    /// with no depth. Nothing is hidden.
    Runs,
}

impl OpaqueOrdering {
    fn frame_ordering(self) -> FrameOrdering {
        match self {
            OpaqueOrdering::Depth => FrameOrdering::Depth,
            OpaqueOrdering::Runs => FrameOrdering::Runs,
        }
    }
}

/// What [`render_ordered`](super::render_ordered) returns: the image and the two counts of pass B
/// fragments that the depth test decided.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpaqueRendered {
    /// The surface after the frame.
    pub image: Image,
    /// The pass B fragments the depth test rejects, because an interior of the same or a later
    /// paint-order number is stored at their pixel (a quad's own strips lie outside its own
    /// interior, so in practice a later one): the work the opaque path does not shade. It counts
    /// fragments, not pixels (three primitives under one interior pixel count 3), one for each
    /// fragment the shader runs, so a write with zero alpha or zero coverage counts. A fragment
    /// the clip-tested line shader discards is neither hidden nor passed. Zero in
    /// [`OpaqueOrdering::Runs`]. A later opaque quad too small for an interior, a strip and a
    /// translucent quad hide nothing here, though [`Rendered::hidden_writes`](super::Rendered)
    /// counts the writes they cover; that count is an upper bound of this one.
    pub hidden_under_interiors: u64,
    /// The pass B fragments the depth test passes, counted as `hidden_under_interiors` is: the
    /// number a precise occlusion query around pass B returns. Zero in
    /// [`OpaqueOrdering::Runs`].
    pub pass_b_passed: u64,
}

/// `scene` drawn over `surface` px cleared to `clear` in `ordering`, with the depth stored to
/// the nearest step.
///
/// # Panics
///
/// As [`render_frame`].
pub(super) fn render_ordered(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: FrameOrdering,
) -> Ordered {
    let how = (ordering, DepthRounding::Nearest);
    render_frame(scene, clear, surface, atlases, how, |_| {})
}

/// [`render_ordered`] with the depth stored under `rounding`, which only depth uses.
///
/// # Panics
///
/// As [`render_frame`].
#[cfg(test)]
pub(super) fn render_ordered_with(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: FrameOrdering,
    rounding: DepthRounding,
) -> Ordered {
    render_frame(scene, clear, surface, atlases, (ordering, rounding), |_| {})
}

/// [`render_ordered`] after `alter` has changed what the packer wrote, to show that the checks
/// of its numbers and run ranges refuse a frame that is wrong.
#[cfg(test)]
pub(super) fn render_altered(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: FrameOrdering,
    alter: impl FnOnce(&mut PackedFrame),
) -> Ordered {
    let how = (ordering, DepthRounding::Nearest);
    render_frame(scene, clear, surface, atlases, how, alter)
}

/// The frame packed, checked and drawn; the one place the orderings are drawn.
///
/// # Panics
///
/// With `FrameOrdering::Depth` for a frame past `MAX_DEPTH_SEQUENCE` numbers, which depth cannot
/// order (`pack::opaque::frame_ordering` says `Runs` for it), when the packer's output is not a
/// split frame, and when a number or a run range it wrote differs from what the scene gives
/// (the module doc lists the checks).
pub(super) fn render_frame(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    (ordering, rounding): (FrameOrdering, DepthRounding),
    alter: impl FnOnce(&mut PackedFrame),
) -> Ordered {
    assert!(
        ordering == FrameOrdering::Runs || frame_ordering(scene) == FrameOrdering::Depth,
        "{DEPTH_SEQUENCE_PANIC}"
    );
    let mut frame = pack_frame(scene, surface, ordering);
    alter(&mut frame);
    check_numbers(scene, surface, ordering, &frame);
    let mut target = Target::new(Image::filled(surface, clear_pixel(clear)));
    let draw = Draw {
        scene,
        frame: &frame,
        atlases,
    };
    match ordering {
        FrameOrdering::Depth => {
            target.depth = Some(DepthTest::new(surface, rounding));
            draw.depth(&mut target);
        }
        FrameOrdering::Runs => draw.runs(&mut target),
    }
    let depth = target.depth.take();
    Ordered {
        image: target.finish().image,
        hidden_under_interiors: depth.as_ref().map_or(0, DepthTest::hidden),
        pass_b_passed: depth.as_ref().map_or(0, DepthTest::passed),
        #[cfg(test)]
        pass_a_overwrites: depth.as_ref().map_or(0, DepthTest::overwrites),
        #[cfg(test)]
        interiors: frame.interiors.len(),
        #[cfg(test)]
        runs: frame.runs.len(),
        #[cfg(test)]
        spanning_runs: spanning_runs(scene, &frame.runs),
    }
}

/// [`render_ordered`] as the public item answers it: the image and the two counts.
pub(super) fn render_public(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
    ordering: OpaqueOrdering,
) -> OpaqueRendered {
    let ordered = render_ordered(scene, clear, surface, atlases, ordering.frame_ordering());
    OpaqueRendered {
        image: ordered.image,
        hidden_under_interiors: ordered.hidden_under_interiors,
        pass_b_passed: ordered.pass_b_passed,
    }
}

/// How many of `runs` end after the quad batch they begin in.
#[cfg(test)]
fn spanning_runs(scene: &Scene, runs: &[Run]) -> usize {
    let batches = scene.batches();
    let spans = |run: &&Run| {
        batches.iter().any(|batch| {
            batch.kind == Kind::Quad
                && batch.range.contains(&run.source.start)
                && run.source.end > batch.range.end
        })
    };
    runs.iter().filter(spans).count()
}

/// What the packer wrote, read back.
pub(super) struct PackedFrame {
    /// The scene's instances as the ring holds them: the quad array holds the strips and the
    /// whole quads, and every instance of a numbered kind carries its number.
    pub(super) data: InstanceData,
    /// The glass array: each surface's fallback quad, with its number. `data`'s own glass list is
    /// empty.
    pub(super) glass_quads: Vec<QuadInstance>,
    /// The opaque array, in ring order: nearest first under depth, in paint order in runs.
    pub(super) interiors: Vec<OpaqueInstance>,
    pub(super) runs: Vec<Run>,
}

/// `scene` packed split in `ordering` and read back.
fn pack_frame(scene: &Scene, surface: Size, ordering: FrameOrdering) -> PackedFrame {
    let ring = Ring::new(RING_BYTES, 1);
    let mut bytes: Vec<u8> = Vec::new();
    let mut runs = Vec::new();
    let split = SplitFrame {
        scene,
        glass: GlassForm::Fallback,
        surface,
        ordering,
    };
    let packed = pack_split(
        &ring,
        0,
        split,
        None,
        |at, instance| {
            let (start, end) = (at as usize, at as usize + instance.len());
            if bytes.len() < end {
                bytes.resize(end, 0);
            }
            bytes[start..end].copy_from_slice(instance);
        },
        &mut runs,
    );
    assert!(
        packed.split && !packed.dropped,
        "the reference's ring holds every frame, so the frame is split"
    );
    assert_eq!(
        packed.sequenced,
        ordering == FrameOrdering::Depth,
        "depth numbers its instances and runs do not"
    );
    let array = |kind: Kind| packed.arrays[kind_index(kind)];
    PackedFrame {
        data: InstanceData {
            shadows: read_array(&bytes, array(Kind::Shadow)),
            glass: Vec::new(),
            quads: read_array(&bytes, array(Kind::Quad)),
            pictures: read_array(&bytes, array(Kind::Picture)),
            lines: read_array(&bytes, array(Kind::Line)),
            glyphs: read_array(&bytes, array(Kind::Glyph)),
            color_glyphs: read_array(&bytes, array(Kind::ColorGlyph)),
        },
        glass_quads: read_array(&bytes, array(Kind::Glass)),
        interiors: read_array(&bytes, packed.arrays[OPAQUE_ARRAY]),
        runs,
    }
}

/// The `count` instances of one array that start at byte `offset`.
fn read_array<T: Pod>(bytes: &[u8], (offset, count): (u64, u32)) -> Vec<T> {
    (0..count as usize)
        .map(|i| {
            let at = offset as usize + i * size_of::<T>();
            bytemuck::pod_read_unaligned(&bytes[at..at + size_of::<T>()])
        })
        .collect()
}

/// The paint-order number written into instance `i` of `kind`; `None` for a glyph, which has no
/// room for it, and for a picture, which is not packed.
fn written_number(frame: &PackedFrame, kind: Kind, i: usize) -> Option<u32> {
    let data = &frame.data;
    match kind {
        Kind::Shadow => Some(data.shadows[i].sequence),
        Kind::Quad => Some(data.quads[i].sequence),
        Kind::Glass => Some(frame.glass_quads[i].sequence),
        Kind::Picture => None,
        Kind::Line => Some(data.lines[i].sequence),
        Kind::ColorGlyph => Some(data.color_glyphs[i].sequence),
        Kind::Glyph => None,
    }
}

/// Compares what the packer wrote with what the scene gives, and panics on a difference. The
/// module doc lists what is checked.
fn check_numbers(scene: &Scene, surface: Size, ordering: FrameOrdering, frame: &PackedFrame) {
    let numbered = ordering == FrameOrdering::Depth;
    let quad_numbers = number_scene(scene, frame, numbered);
    let quads = scene.quad_instances();
    let cuts: Vec<Split> = quads
        .map(|quad| split_quad(&quad, snap_clip(quad.clip, surface), surface))
        .collect();
    check_pieces(frame, &quad_numbers, &cuts);
    check_interiors(frame, &quad_numbers, &cuts, numbered);
    check_runs(frame, &cuts);
}

/// Walks the scene's batches with a [`Sequencer`] and checks the number written into every
/// shadow, glass fallback, line and colour glyph (a glyph has none). Returns the number each scene
/// quad must give its pieces and interior. With no numbering every number is 0.
fn number_scene(scene: &Scene, frame: &PackedFrame, numbered: bool) -> Vec<u32> {
    let mut quad_numbers = vec![0; scene.instance_counts()[kind_index(Kind::Quad)]];
    let mut sequencer = Sequencer::new();
    scene.for_each_batch(|batch| {
        let first = sequencer.batch(&batch);
        for (offset, i) in batch.range.clone().enumerate() {
            let expected = if numbered { first + offset as u32 } else { 0 };
            if batch.kind == Kind::Quad {
                quad_numbers[i as usize] = expected;
            } else if let Some(written) = written_number(frame, batch.kind, i as usize) {
                assert_eq!(
                    written, expected,
                    "{:?} {i}: the packer's number",
                    batch.kind
                );
            }
        }
    });
    quad_numbers
}

/// How many instances of the quad array a quad leaves: its strips, or itself when it has no
/// interior.
fn piece_count(cut: &Split) -> u32 {
    match cut.interior {
        Some(_) => u32::from(cut.strip_count),
        None => 1,
    }
}

/// The pieces of the quad array are the quads' pieces in paint order, each with its quad's
/// number.
fn check_pieces(frame: &PackedFrame, quad_numbers: &[u32], cuts: &[Split]) {
    let expected: Vec<u32> = cuts
        .iter()
        .zip(quad_numbers)
        .flat_map(|(cut, number)| std::iter::repeat_n(*number, piece_count(cut) as usize))
        .collect();
    let written: Vec<u32> = frame
        .data
        .quads
        .iter()
        .map(|piece| piece.sequence)
        .collect();
    assert_eq!(
        written.len(),
        expected.len(),
        "the quad array's piece count"
    );
    let wrong = written.iter().zip(&expected).position(|(w, e)| w != e);
    assert!(
        wrong.is_none(),
        "quad piece {wrong:?} carries number {:?}, its quad's is {:?}",
        wrong.map(|at| written[at]),
        wrong.map(|at| expected[at])
    );
}

/// The opaque array holds the interiors of the quads that have one, with their numbers and
/// rectangles: in paint order, or nearest first under depth. The numbers of the quads are unique
/// and rise in paint order, so under depth the exact comparison also makes them strictly fall.
fn check_interiors(frame: &PackedFrame, quad_numbers: &[u32], cuts: &[Split], numbered: bool) {
    let mut expected: Vec<(u32, [u16; 4])> = cuts
        .iter()
        .zip(quad_numbers)
        .filter_map(|(cut, number)| Some((*number, interior_rect(cut.interior?))))
        .collect();
    if numbered {
        expected.reverse();
    }
    let written: Vec<(u32, [u16; 4])> = frame
        .interiors
        .iter()
        .map(|interior| (interior.sequence, interior.rect))
        .collect();
    assert_eq!(written.len(), expected.len(), "the opaque array's length");
    let wrong = written.iter().zip(&expected).position(|(w, e)| w != e);
    assert!(
        wrong.is_none(),
        "interior {wrong:?} is {:?}, its quad's is {:?}",
        wrong.map(|at| written[at]),
        wrong.map(|at| expected[at])
    );
}

fn interior_rect(interior: crate::clip::PixelRect) -> [u16; 4] {
    [interior.x, interior.y, interior.w, interior.h].map(|v| u16::try_from(v).unwrap_or(u16::MAX))
}

/// A run's pieces and interiors are those of the quads it covers, and the runs follow one
/// another.
fn check_runs(frame: &PackedFrame, cuts: &[Split]) {
    let mut next = (0, 0, 0);
    for run in &frame.runs {
        let covered = &cuts[range_of(&run.source)];
        let pieces: u32 = covered.iter().map(piece_count).sum();
        let interiors = covered.iter().filter(|cut| cut.interior.is_some()).count() as u32;
        let expected = (
            run.source.start..run.source.end,
            next.1..next.1 + interiors,
            next.2..next.2 + pieces,
        );
        assert_eq!(
            run.source.start, next.0,
            "a run starts where the last ended"
        );
        assert_eq!(
            (
                run.source.clone(),
                run.interiors.clone(),
                run.pieces.clone()
            ),
            expected,
            "a run's interiors and pieces are those of its quads"
        );
        next = (run.source.end, run.interiors.end, run.pieces.end);
    }
    assert_eq!(next.0 as usize, cuts.len(), "the runs cover every quad");
}

/// A frame being drawn: what it was made from and what the packer made of it.
struct Draw<'a> {
    scene: &'a Scene,
    frame: &'a PackedFrame,
    atlases: &'a ReferenceAtlases,
}

impl Draw<'_> {
    /// Pass A, then pass B.
    fn depth(&self, target: &mut Target) {
        depth_of(target).begin_pass_a();
        for interior in &self.frame.interiors {
            draw_interior(target, interior);
        }
        depth_of(target).begin_pass_b();
        let mut sequencer = Sequencer::new();
        self.scene.for_each_batch(|batch| {
            // Every batch takes its number first, so a batch drawn as nothing still counts.
            let first = sequencer.batch(&batch);
            self.numbered_batch(target, &batch, first);
        });
    }

    /// Every batch in paint order; a quad batch is its runs.
    fn runs(&self, target: &mut Target) {
        self.scene.for_each_batch(|batch| {
            if batch.kind != Kind::Quad {
                for i in batch.range.clone() {
                    self.piece(target, batch.kind, i as usize);
                }
                return;
            }
            for run in self.runs_of(&batch) {
                self.run(target, run);
            }
        });
    }

    /// One run: its interiors in paint order, then its strips and whole quads.
    fn run(&self, target: &mut Target, run: &Run) {
        let interiors = &self.frame.interiors[range_of(&run.interiors)];
        for interior in interiors {
            draw_interior(target, interior);
        }
        for slot in run.pieces.clone() {
            self.piece(target, Kind::Quad, slot as usize);
        }
    }

    /// The runs of `batch`: those that begin among its quads. A run may reach into the next quad
    /// batch when nothing of another kind lies between them, and then draws there no more.
    fn runs_of<'r>(&'r self, batch: &'r Batch) -> impl Iterator<Item = &'r Run> {
        self.frame
            .runs
            .iter()
            .filter(|run| batch.range.contains(&run.source.start))
    }

    /// Pass B for one batch, whose first number is `first`: each instance with the depth of its
    /// number (checked by `check_numbers`), a quad batch through its runs.
    fn numbered_batch(&self, target: &mut Target, batch: &Batch, first: u32) {
        if batch.kind == Kind::Quad {
            for run in self.runs_of(batch) {
                for slot in run.pieces.clone() {
                    set_number(target, self.frame.data.quads[slot as usize].sequence);
                    self.piece(target, Kind::Quad, slot as usize);
                }
            }
            return;
        }
        for i in batch.range.clone() {
            // A glyph batch's number is its batch's, which the recorder pushes.
            let written = written_number(self.frame, batch.kind, i as usize);
            set_number(target, written.unwrap_or(first));
            self.piece(target, batch.kind, i as usize);
        }
    }

    /// Instance `i` of `kind` drawn with no per-pixel clip test, as the clamped routing does.
    fn piece(&self, target: &mut Target, kind: Kind, i: usize) {
        if kind == Kind::Glass {
            clamped::draw_quad(target, &self.frame.glass_quads[i]);
            return;
        }
        let data = &self.frame.data;
        clamped::draw_instance(target, self.scene, data, (kind, i), self.atlases);
    }
}

fn range_of(range: &Range<u32>) -> Range<usize> {
    range.start as usize..range.end as usize
}

fn depth_of(target: &mut Target) -> &mut DepthTest {
    target
        .depth
        .as_mut()
        .expect("depth mode draws with a depth test")
}

/// The writes that follow are of the primitive numbered `number`.
fn set_number(target: &mut Target, number: u32) {
    depth_of(target).set_depth(sequence_depth(number));
}

/// An interior: the opaque shader's two stages over the pixels of its rectangle, the fill written
/// as it is. Under depth its depth is its vertex stage's.
fn draw_interior(target: &mut Target, interior: &OpaqueInstance) {
    let size = target.size();
    let varying = opaque_vs_main(interior, 0, [size.w as f32, size.h as f32]);
    if let Some(depth) = target.depth.as_mut() {
        depth.set_depth(varying.position[2]);
    }
    let color = opaque_fs_main(&varying);
    let rect = rect_of(interior.rect.map(f32::from));
    for_each_covered(rect, size, |x, y, _| target.write_flat(x, y, color));
}
