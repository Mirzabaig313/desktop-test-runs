//! The quads that glass backdrops draw, in a frame that cuts the scene's.

use bytemuck::bytes_of;

use super::*;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
use crate::pack::packed_end;
use crate::picture_plan::PictureStamps;
use crate::test_support::glass_page;

const PAGE: Size = Size { w: 96, h: 96 };

/// The bytes a quad takes in the ring.
const QUAD_BYTES: u64 = size_of::<QuadInstance>() as u64;

fn facts() -> FrameFacts {
    FrameFacts {
        surface: PAGE,
        clear: Rgba(255, 255, 255, 255),
        atlas_uploaded: false,
    }
}

/// `scene` packed split into a slice of `bytes`, with what was written.
fn pack(scene: &Scene, plan: &GlassPlan, ordering: FrameOrdering, bytes: u64) -> (Packed, Vec<u8>) {
    let mut ring = vec![0; bytes as usize];
    let frame = SplitFrame {
        scene,
        glass: GlassForm::Pass(plan),
        surface: PAGE,
        ordering,
    };
    let write = |at: u64, data: &[u8]| ring[at as usize..][..data.len()].copy_from_slice(data);
    let packed = pack_split(&Ring::new(bytes, 1), 0, frame, None, write, &mut Vec::new());
    (packed, ring)
}

/// Asserts that `packed` holds the quads the backdrops of `plan` draw as `scene` has them.
fn assert_whole(scene: &Scene, plan: &GlassPlan, packed: &Packed, ring: &[u8]) {
    let drawn = plan.backdrop_quads();
    let whole = packed.whole_quads;
    assert!(whole.first <= drawn.start && drawn.end <= whole.first + whole.count);
    let quads: Vec<QuadInstance> = scene.quad_instances().collect();
    for index in drawn {
        let written =
            read_instance::<QuadInstance>(ring, (whole.start, whole.count), index - whole.first);
        let quad = &quads[index as usize];
        assert_eq!(bytes_of(&written), bytes_of(quad), "quad {index}");
    }
}

#[test]
fn a_split_frame_keeps_backdrop_quads_whole() {
    let scene = glass_page(true);
    let mut plan = GlassPlan::new();
    plan.make(
        (&scene, &PictureStamps::ALL),
        facts(),
        &mut BackdropKeys::new(),
    );
    let drawn = plan.backdrop_quads();
    assert!(!drawn.is_empty(), "the surfaces lie over quads");
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let (packed, ring) = pack(&scene, &plan, ordering, 1 << 20);
        assert!(packed.split);
        assert!(packed.arrays[OPAQUE_ARRAY].1 > 0, "a quad is cut");
        assert_whole(&scene, &plan, &packed, &ring);
        // After every array, and no more of them than the backdrops draw.
        assert!(packed.whole_quads.start >= packed_end(&packed.arrays));
        assert_eq!(packed.whole_quads.count, drawn.end - drawn.start);
    }
}

#[test]
fn a_kept_backdrop_copies_no_quad() {
    let scene = glass_page(true);
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    for blurs in [true, false] {
        plan.make((&scene, &PictureStamps::ALL), facts(), &mut keys);
        keys.commit();
        assert_eq!(plan.has_steps(), blurs);
    }
    assert!(plan.backdrop_quads().is_empty());
    let (packed, _) = pack(&scene, &plan, FrameOrdering::Depth, 1 << 20);
    assert!(packed.split);
    assert_eq!(packed.whole_quads.count, 0);
}

#[test]
fn quads_that_do_not_fit_leave_the_frame_uncut() {
    let scene = glass_page(true);
    let mut plan = GlassPlan::new();
    plan.make(
        (&scene, &PictureStamps::ALL),
        facts(),
        &mut BackdropKeys::new(),
    );
    let (split, _) = pack(&scene, &plan, FrameOrdering::Depth, 1 << 20);
    let whole = split.whole_quads;
    let all = whole.start + u64::from(whole.count) * QUAD_BYTES;
    let (fits, _) = pack(&scene, &plan, FrameOrdering::Depth, all);
    assert!(fits.split);
    // The pieces alone still fit: without the check, the last copies would be written past the slice.
    let (packed, ring) = pack(&scene, &plan, FrameOrdering::Depth, all - 1);
    assert!(!packed.split && packed.split_skipped && !packed.dropped);
    assert_whole(&scene, &plan, &packed, &ring);
}
