use ash::vk::{self, Handle};

use super::*;
use crate::color::Rgba;
use crate::draw_plan::GlassForm;
use crate::draw_plan::Packing;
use crate::pack::opaque::{MAX_DEPTH_SEQUENCE, WARN_DEPTH_SEQUENCE_FULL};
use crate::pack::{OPAQUE_ARRAY, pack_instances};
use crate::scene::{Glyph, Quad};
use crate::test_support::rect;

const SURFACE: Size = Size { w: 400, h: 800 };
const BIG: u64 = 32 << 20;

fn opaque(scene: &mut Scene, x: f32, y: f32, side: f32) {
    let fill = Rgba(10, 20, 30, 255);
    scene.push_quad(Quad {
        bounds: rect(x, y, side, side),
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    });
}

/// Two opaque cards, a glyph over the first, and a card over the glyph.
fn cards_over_text() -> Scene {
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 120.0);
    opaque(&mut scene, 0.0, 200.0, 120.0);
    scene.push_glyph(Glyph {
        bounds: rect(10.0, 10.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: Rgba(255, 255, 255, 255),
    });
    opaque(&mut scene, 8.0, 8.0, 100.0);
    scene
}

fn quads(count: u32) -> Scene {
    let mut scene = Scene::default();
    for i in 0..count {
        opaque(&mut scene, (i % 90) as f32 * 4.0, (i / 90) as f32, 4.0);
    }
    scene
}

/// What one packing step did: the writes it made and the warnings it raised.
#[derive(Default)]
struct Trace {
    writes: Vec<(u64, usize)>,
    warnings: Vec<&'static str>,
}

fn run(scene: &Scene, free: Range<u64>, depth: bool, runs: &mut RunStore) -> (Packings, Trace) {
    let mut trace = Trace::default();
    let writes = std::cell::RefCell::new(Vec::new());
    let packings = pack_modes(
        ModesRequest {
            scene,
            surface: SURFACE,
            free,
            depth_comparison: depth,
        },
        runs,
        |offset, bytes| writes.borrow_mut().push((offset, bytes.len())),
        &mut |kind| trace.warnings.push(kind),
    );
    trace.writes = writes.into_inner();
    (packings, trace)
}

/// Every byte a packing step wrote lies in `free` and below `packings.end`, the range the caller
/// wipes, so a packing that was refused after it wrote is wiped too.
fn assert_writes_are_wiped(packings: &Packings, trace: &Trace, free: &Range<u64>) {
    for &(offset, len) in &trace.writes {
        assert!(
            offset >= free.start && offset + len as u64 <= packings.end,
            "a write of {len} at {offset} is outside {}..{}",
            free.start,
            packings.end
        );
    }
}

fn modes_of(packings: &Packings) -> Vec<Mode> {
    packings.to_draw().map(|p| p.mode).collect()
}

fn placed(packings: &Packings, mode: Mode) -> &Placed {
    packings
        .to_draw()
        .find(|p| p.mode == mode)
        .unwrap_or_else(|| panic!("{mode:?} was not packed"))
}

#[test]
fn each_mode_has_its_own_plan_row() {
    let stage_one = Mode::StageOne.plan();
    assert!(!stage_one.ask.sequence_numbers && !stage_one.ask.split && !stage_one.ask.depth);
    assert_eq!(stage_one.layout, FrameLayout::Plain);
    let depth = Mode::Depth.plan();
    assert!(depth.ask.sequence_numbers && depth.ask.split && depth.ask.depth);
    assert_eq!(depth.layout, FrameLayout::Depth);
    let runs = Mode::Runs.plan();
    assert!(runs.ask.sequence_numbers && runs.ask.split && !runs.ask.depth);
    assert_eq!(runs.layout, FrameLayout::Runs);
    for mode in [Mode::StageOne, Mode::Depth, Mode::Runs] {
        assert_eq!(mode.plan().set, PipelineSet::Clamped, "{mode:?}");
    }
    // Stage 1 and runs draw in the colour-only pass; only depth has a depth attachment.
    assert_eq!(stage_one.pass(), RenderPassUse::ColourOnly);
    assert_eq!(runs.pass(), RenderPassUse::ColourOnly);
    assert_eq!(depth.pass(), RenderPassUse::ColourDepth);
}

#[test]
fn each_mode_asks_for_its_own_packing() {
    let packing = |mode: Mode, fits: bool| choose_packing(mode.plan().ask, || fits);
    assert_eq!(packing(Mode::StageOne, true), Packing::Plain);
    assert_eq!(packing(Mode::StageOne, false), Packing::Plain);
    assert_eq!(
        packing(Mode::Depth, true),
        Packing::Split(FrameOrdering::Depth)
    );
    assert_eq!(
        packing(Mode::Runs, true),
        Packing::Split(FrameOrdering::Runs)
    );
    assert_eq!(
        packing(Mode::Runs, false),
        Packing::Split(FrameOrdering::Runs)
    );
    // The trap `is_meant` closes: a depth ask for a frame depth cannot order is answered with
    // runs, and so never reaches a comparison as depth.
    assert_eq!(
        packing(Mode::Depth, false),
        Packing::Split(FrameOrdering::Runs)
    );
}

#[test]
fn modes_name_their_ordering_in_the_line() {
    assert_eq!(Mode::StageOne.ordering(), None);
    assert_eq!(Mode::Depth.ordering(), Some(FrameOrdering::Depth));
    assert_eq!(Mode::Runs.ordering(), Some(FrameOrdering::Runs));
}

#[test]
fn depth_mode_gives_two_comparisons_and_runs_one() {
    assert_eq!(
        wanted_modes(true),
        [Mode::StageOne, Mode::Depth, Mode::Runs]
    );
    assert_eq!(wanted_modes(false), [Mode::StageOne, Mode::Runs]);
    assert_eq!(MAX_MODES, wanted_modes(true).len());
}

#[test]
fn the_depth_comparison_needs_both_depths() {
    assert!(depth_comparison(true, true));
    // Runs mode, or `depth=0`: no lab depth pass.
    assert!(!depth_comparison(false, true));
    // The mode fell back to runs after the lab was made.
    assert!(!depth_comparison(true, false));
    assert!(!depth_comparison(false, false));
}

#[test]
fn a_depth_target_still_draws_colour_modes() {
    let colour = LabPass {
        render_pass: vk::RenderPass::from_raw(1),
        framebuffer: vk::Framebuffer::from_raw(2),
        with_depth: false,
    };
    let depth = LabPass {
        render_pass: vk::RenderPass::from_raw(3),
        framebuffer: vk::Framebuffer::from_raw(4),
        with_depth: true,
    };
    // The target has a depth half, and stage 1 and runs still begin the colour-only pass.
    assert_eq!(
        pass_for(RenderPassUse::ColourOnly, colour, Some(depth)),
        Some(colour)
    );
    assert_eq!(
        pass_for(RenderPassUse::ColourDepth, colour, Some(depth)),
        Some(depth)
    );
    // Depth needs the half.
    assert_eq!(pass_for(RenderPassUse::ColourDepth, colour, None), None);
    assert_eq!(
        pass_for(RenderPassUse::ColourOnly, colour, None),
        Some(colour)
    );
}

#[test]
fn packings_follow_each_other_in_free_bytes() {
    let scene = cards_over_text();
    let free = 4096..4096 + (1 << 20);
    let (packings, trace) = run(&scene, free.clone(), true, &mut RunStore::default());
    assert_eq!(
        modes_of(&packings),
        [Mode::StageOne, Mode::Depth, Mode::Runs]
    );
    assert!(!packings.missing && trace.warnings.is_empty());
    // Every write is inside the free bytes.
    assert!(!trace.writes.is_empty());
    for &(offset, len) in &trace.writes {
        assert!(
            offset >= free.start && offset + len as u64 <= free.end,
            "{offset} {len}"
        );
    }
    // Each packing starts where the one before ended, and none overlaps another.
    let mut end = free.start;
    for placed in packings.to_draw() {
        let arrays = &placed.packed.arrays;
        let first = arrays.iter().map(|&(start, _)| start).min().unwrap();
        assert!(
            first >= end,
            "{:?} starts at {first}, before {end}",
            placed.mode
        );
        end = packed_end(arrays);
        assert_eq!(first % 16, 0);
    }
    assert_eq!(packings.end, end);
    assert!(packings.end <= free.end);
}

#[test]
fn each_mode_gets_the_layout_it_means() {
    let scene = cards_over_text();
    let (packings, _) = run(&scene, 0..BIG, true, &mut RunStore::default());
    for placed in packings.to_draw() {
        assert_eq!(
            FrameLayout::of(&placed.packed),
            placed.mode.plan().layout,
            "{:?}",
            placed.mode
        );
        assert!(is_meant(placed.mode, &placed.packed));
    }
    // The depth comparison is never fed the runs packing: only depth is numbered.
    assert!(placed(&packings, Mode::Depth).packed.sequenced);
    assert!(!placed(&packings, Mode::Runs).packed.sequenced);
    assert!(placed(&packings, Mode::Runs).packed.split);
    assert!(!placed(&packings, Mode::StageOne).packed.split);
    assert_eq!(
        placed(&packings, Mode::StageOne).packed.arrays[OPAQUE_ARRAY].1,
        0
    );
}

#[test]
fn a_packing_is_meant_for_one_mode() {
    let scene = cards_over_text();
    let (packings, _) = run(&scene, 0..BIG, true, &mut RunStore::default());
    let stage_one = placed(&packings, Mode::StageOne).packed;
    let depth = placed(&packings, Mode::Depth).packed;
    let runs = placed(&packings, Mode::Runs).packed;
    for (mode, packed) in [
        (Mode::StageOne, stage_one),
        (Mode::Depth, depth),
        (Mode::Runs, runs),
    ] {
        assert!(is_meant(mode, &packed), "{mode:?}");
    }
    // Depth fed the runs packing, or the unsplit one, is not a depth verdict.
    assert!(!is_meant(Mode::Depth, &runs));
    assert!(!is_meant(Mode::Depth, &stage_one));
    assert!(!is_meant(Mode::Runs, &depth));
    assert!(!is_meant(Mode::StageOne, &depth));
    // A packing that lost instances is another image than the mode's.
    let ring = Ring::new(64, 1);
    let dropped = pack_instances(&ring, 0, &scene, GlassForm::Fallback, |_, _| {});
    assert!(dropped.dropped);
    assert!(!is_meant(Mode::StageOne, &dropped));
}

#[test]
fn an_overflow_frame_gives_no_depth_verdict() {
    let scene = quads(MAX_DEPTH_SEQUENCE + 1);
    assert_eq!(frame_ordering(&scene), FrameOrdering::Runs);
    let (packings, trace) = run(&scene, 0..BIG, true, &mut RunStore::default());
    // Stage 1 and runs compare; depth, which cannot order the frame, is left out and counted
    // once as unavailable, never as the app frame's own `DepthSequenceFull`.
    assert_eq!(modes_of(&packings), [Mode::StageOne, Mode::Runs]);
    assert!(packings.missing);
    assert_eq!(trace.warnings, [WARN_IDENTITY_UNAVAILABLE]);
    assert!(!trace.warnings.contains(&WARN_DEPTH_SEQUENCE_FULL));
    assert_writes_are_wiped(&packings, &trace, &(0..BIG));
}

#[test]
fn overflow_runs_follow_stage_one_directly() {
    let scene = quads(MAX_DEPTH_SEQUENCE + 1);
    let (packings, trace) = run(&scene, 0..BIG, true, &mut RunStore::default());
    let stage_one_end = packed_end(&placed(&packings, Mode::StageOne).packed.arrays);
    let runs = placed(&packings, Mode::Runs).packed.arrays;
    let runs_start = runs.iter().map(|&(start, _)| start).min().unwrap();
    // Depth is not packed at all, so the runs packing starts where stage 1 ended, and no write
    // falls in between.
    assert_eq!(runs_start, stage_one_end);
    assert!(!trace.writes.is_empty());
    for &(offset, _) in &trace.writes {
        assert!(offset < stage_one_end || offset >= runs_start, "{offset}");
    }
}

#[test]
fn a_mode_without_room_gets_no_verdict() {
    let scene = cards_over_text();
    let (all, _) = run(&scene, 0..BIG, true, &mut RunStore::default());
    let end_of = |mode: Mode| packed_end(&placed(&all, mode).packed.arrays);
    // Room for stage 1 and depth, not for runs: runs is left out and counted.
    let free = 0..end_of(Mode::Depth);
    let (packings, trace) = run(&scene, free.clone(), true, &mut RunStore::default());
    assert_eq!(modes_of(&packings), [Mode::StageOne, Mode::Depth]);
    assert!(packings.missing);
    assert_eq!(trace.warnings, [WARN_IDENTITY_UNAVAILABLE]);
    assert_writes_are_wiped(&packings, &trace, &free);
    assert!(packings.end >= end_of(Mode::Depth));
    // Room for stage 1 only: nothing is compared, so nothing is drawn.
    let free = 0..end_of(Mode::StageOne);
    let (alone, trace) = run(&scene, free.clone(), true, &mut RunStore::default());
    assert!(alone.missing);
    assert_eq!(alone.to_draw().count(), 0);
    assert_eq!(trace.warnings, [WARN_IDENTITY_UNAVAILABLE; 2]);
    assert_writes_are_wiped(&alone, &trace, &free);
}

#[test]
fn a_refused_packing_is_inside_the_wiped_range() {
    let scene = cards_over_text();
    let (all, _) = run(&scene, 0..BIG, true, &mut RunStore::default());
    let end_of = |mode: Mode| packed_end(&placed(&all, mode).packed.arrays);
    let (depth_end, runs_end) = (end_of(Mode::Depth), end_of(Mode::Runs));
    let mut written_then_refused = 0;
    // Room for stage 1 and depth and some of runs, in every size short of all of it: the runs
    // packing falls back and drops instances, and what it wrote stays in the ring.
    for room_end in (depth_end..runs_end).step_by(16) {
        let free = 0..room_end;
        let (packings, trace) = run(&scene, free.clone(), true, &mut RunStore::default());
        assert_writes_are_wiped(&packings, &trace, &free);
        assert!(packings.end >= depth_end, "room {room_end}");
        let refused = modes_of(&packings) == [Mode::StageOne, Mode::Depth];
        if refused && trace.writes.iter().any(|&(offset, _)| offset >= depth_end) {
            written_then_refused += 1;
        }
    }
    assert!(
        written_then_refused > 0,
        "no size made runs write, then fail"
    );
}

#[test]
fn no_room_for_stage_one_stops_the_check() {
    let scene = cards_over_text();
    let (packings, trace) = run(&scene, 0..0, true, &mut RunStore::default());
    assert!(packings.missing);
    assert_eq!(packings.to_draw().count(), 0);
    // Counted once, and nothing else was packed after the mode that is the reference.
    assert_eq!(trace.warnings, [WARN_IDENTITY_UNAVAILABLE]);
    assert!(trace.writes.is_empty());
}

#[test]
fn the_check_packs_without_the_damage_tracker() {
    let scene = cards_over_text();
    let (packings, _) = run(&scene, 0..BIG, true, &mut RunStore::default());
    assert!(packings.to_draw().count() > 1);
    for placed in packings.to_draw() {
        assert!(placed.packed.damage.is_none(), "{:?}", placed.mode);
    }
}

#[test]
fn the_two_split_packings_keep_their_own_runs() {
    let scene = cards_over_text();
    let mut runs = RunStore::default();
    let _ = run(&scene, 0..BIG, true, &mut runs);
    assert!(!runs.of(Mode::Depth).is_empty());
    assert!(!runs.of(Mode::Runs).is_empty());
    assert!(runs.of(Mode::StageOne).is_empty());
    // A later frame reuses them: a smaller scene replaces what a larger one left.
    let mut small = Scene::default();
    opaque(&mut small, 0.0, 0.0, 120.0);
    let _ = run(&small, 0..BIG, true, &mut runs);
    assert_eq!(runs.of(Mode::Depth).len(), 1);
    assert_eq!(runs.of(Mode::Runs).len(), 1);
}

#[test]
fn runs_mode_packs_stage_one_and_runs_only() {
    let scene = cards_over_text();
    let (packings, trace) = run(&scene, 0..BIG, false, &mut RunStore::default());
    assert_eq!(modes_of(&packings), [Mode::StageOne, Mode::Runs]);
    assert!(!packings.missing && trace.warnings.is_empty());
}
