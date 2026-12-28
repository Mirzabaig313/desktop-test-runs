//! The opaque path on the CPU: packs a scene with `pack_split`, reads the arrays back as the GPU
//! would, and draws them in one of two orderings.
//!
//! - Depth: pass A draws the interiors, nearest first, with the depth test LESS and a depth write.
//!   Pass B draws the rest in paint order with the test and no write. A primitive's depth is that
//!   of its paint-order number.
//! - Runs: each run draws its interiors, then its strips and whole quads. There is no depth.
//!
//! Before a frame is drawn, the numbers, interiors and run ranges of the packer are compared with
//! what [`Sequencer`] and `split_quad` give for the scene. Any difference panics.
//!
//! A GPU's early depth test and tile memory are not modelled. Every vertex of a primitive has the
//! same depth, so interpolation cannot change it.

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

/// So large that no frame is cut. The buffer behind it grows only as far as the packer writes.
const RING_BYTES: u64 = 1 << 32;

const DEPTH_SEQUENCE_PANIC: &str =
    "a frame past MAX_DEPTH_SEQUENCE numbers cannot be ordered by depth";

pub(super) struct Ordered {
    pub(super) image: Image,
    /// See [`OpaqueRendered::hidden_under_interiors`].
    pub(super) hidden_under_interiors: u64,
    /// See [`OpaqueRendered::pass_b_passed`].
    pub(super) pass_b_passed: u64,
    /// Pass A writes over a pixel that pass A had written. Zero when the interiors are front to
    /// back.
    #[cfg(test)]
    pub(super) pass_a_overwrites: u64,
    #[cfg(test)]
    pub(super) interiors: usize,
    #[cfg(test)]
    pub(super) runs: usize,
    /// The runs that reach into the next quad batch.
    #[cfg(test)]
    pub(super) spanning_runs: usize,
}

/// How the opaque path keeps paint order. Both ways draw the same image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpaqueOrdering {
    /// The interiors first, nearest first, with a depth test and write, then every other instance
    /// in paint order with the test and no write.
    Depth,
    /// Each run of quads draws its interiors, then its strips and whole quads, with no depth.
    /// Nothing is hidden.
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

/// What [`render_ordered`](super::render_ordered) returns.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpaqueRendered {
    /// The surface after the frame.
    pub image: Image,
    /// The fragments of the second pass that the depth test rejects, because a later opaque
    /// interior covers their pixel: the work the opaque path does not shade. It counts fragments,
    /// not pixels, transparent ones too, but not those a line's clip test discards. Zero in
    /// [`OpaqueOrdering::Runs`]. Never more than [`Rendered::hidden_writes`](super::Rendered).
    pub hidden_under_interiors: u64,
    /// The fragments of the second pass that pass the depth test, which is what a precise occlusion
    /// query around it counts. Zero in [`OpaqueOrdering::Runs`].
    pub pass_b_passed: u64,
}

/// [`render_frame`] with the depth rounded to the nearest step.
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

/// [`render_ordered`] after `alter` changed what the packer wrote, to test the checks.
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

/// Packs the frame, checks it and draws it.
///
/// # Panics
///
/// As [`super::render_ordered`].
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
    /// The quad array holds the strips and the whole quads. The glass list is empty.
    pub(super) data: InstanceData,
    /// Each surface's fallback quad.
    pub(super) glass_quads: Vec<QuadInstance>,
    /// In ring order: nearest first under depth, in paint order in runs.
    pub(super) interiors: Vec<OpaqueInstance>,
    pub(super) runs: Vec<Run>,
}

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

fn read_array<T: Pod>(bytes: &[u8], (offset, count): (u64, u32)) -> Vec<T> {
    (0..count as usize)
        .map(|i| {
            let at = offset as usize + i * size_of::<T>();
            bytemuck::pod_read_unaligned(&bytes[at..at + size_of::<T>()])
        })
        .collect()
}

/// `None` for a grey glyph, which has no room for a number.
fn written_number(frame: &PackedFrame, kind: Kind, i: usize) -> Option<u32> {
    let data = &frame.data;
    match kind {
        Kind::Shadow => Some(data.shadows[i].sequence),
        Kind::Quad => Some(data.quads[i].sequence),
        Kind::Glass => Some(frame.glass_quads[i].sequence),
        Kind::Picture => Some(data.pictures[i].sequence),
        Kind::Line => Some(data.lines[i].sequence),
        Kind::ColorGlyph => Some(data.color_glyphs[i].sequence),
        Kind::Glyph => None,
    }
}

/// Panics when the packer's output is not what the scene gives.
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

/// Checks the numbers of all kinds but quads. Returns the number of each scene quad.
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

/// How many instances of the quad array a quad gives.
fn piece_count(cut: &Split) -> u32 {
    match cut.interior {
        Some(_) => u32::from(cut.strip_count),
        None => 1,
    }
}

/// The pieces are in paint order, each with its quad's number.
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

/// The interiors are in paint order, or nearest first when numbered.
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

/// The runs follow one another, and each has the pieces and interiors of its quads.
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

struct Draw<'a> {
    scene: &'a Scene,
    frame: &'a PackedFrame,
    atlases: &'a ReferenceAtlases,
}

impl Draw<'_> {
    fn depth(&self, target: &mut Target) {
        depth_of(target).begin_pass_a();
        for interior in &self.frame.interiors {
            draw_interior(target, interior);
        }
        depth_of(target).begin_pass_b();
        let mut sequencer = Sequencer::new();
        self.scene.for_each_batch(|batch| {
            // A batch that draws nothing still takes its numbers.
            let first = sequencer.batch(&batch);
            self.numbered_batch(target, &batch, first);
        });
    }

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

    fn run(&self, target: &mut Target, run: &Run) {
        let interiors = &self.frame.interiors[range_of(&run.interiors)];
        for interior in interiors {
            draw_interior(target, interior);
        }
        for slot in run.pieces.clone() {
            self.piece(target, Kind::Quad, slot as usize);
        }
    }

    /// The runs that begin in `batch`. One may reach into the next quad batch, which then does not
    /// draw it again.
    fn runs_of<'r>(&'r self, batch: &'r Batch) -> impl Iterator<Item = &'r Run> {
        self.frame
            .runs
            .iter()
            .filter(|run| batch.range.contains(&run.source.start))
    }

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
            // A grey glyph takes its batch's number, which the backend pushes.
            let written = written_number(self.frame, batch.kind, i as usize);
            set_number(target, written.unwrap_or(first));
            self.piece(target, batch.kind, i as usize);
        }
    }

    /// Draws instance `i` of `kind` with the clamped routing.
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

/// The writes that follow have the depth of `number`.
fn set_number(target: &mut Target, number: u32) {
    depth_of(target).set_depth(sequence_depth(number));
}

/// Writes the fill over the interior's rectangle with no blending.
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
