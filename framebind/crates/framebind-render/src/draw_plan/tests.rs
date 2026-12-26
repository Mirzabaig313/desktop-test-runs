use std::cell::Cell;

use super::lab::{LabUser, LabUsers, lab_passes_run, skipped_for_layout};
use super::*;
use crate::color::Rgba;
use crate::damage::{DamageTracker, FrameFacts, Region};
use crate::geometry::{Rect, Size};
use crate::picture_plan::PictureStamps;
use crate::renderer_config::RendererConfig;
use crate::scene::{ColorGlyph, Glyph, Line, Quad, Scene, Shadow};
use crate::test_support::rect;

const SURFACE: Size = Size { w: 400, h: 800 };
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const CLAMPED: PipelineSet = PipelineSet::Clamped;
const BOTH: AtlasUse = AtlasUse {
    grey: true,
    color: true,
};
const QUADS: usize = Kind::Quad.index();

fn quad(scene: &mut Scene, bounds: Rect, alpha: u8) {
    let fill = Rgba(10, 20, 30, alpha);
    scene.push_quad(Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    });
}

fn opaque(scene: &mut Scene, x: f32, y: f32, side: f32) {
    quad(scene, rect(x, y, side, side), 255);
}

fn glyph(scene: &mut Scene, x: f32, y: f32) {
    scene.push_glyph(Glyph {
        bounds: rect(x, y, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        color: WHITE,
    });
}

fn color_glyph(scene: &mut Scene, x: f32, y: f32) {
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(x, y, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        opacity: 255,
    });
}

/// Two opaque cards, a glyph over the first, and a card over the glyph (a second layer): the
/// batches are quads 0..2, the glyph, quads 2..3.
fn cards_over_text() -> Scene {
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 120.0);
    opaque(&mut scene, 0.0, 200.0, 120.0);
    glyph(&mut scene, 10.0, 10.0);
    opaque(&mut scene, 8.0, 8.0, 100.0);
    scene
}

/// A scene packed into a 1 MiB ring, split in the given ordering.
struct Frame {
    scene: Scene,
    packed: Packed,
    runs: Vec<Run>,
    routes: LineRoutes,
}

impl Frame {
    fn split(scene: Scene, ordering: FrameOrdering) -> Self {
        Self::split_in(scene, ordering, &Ring::new(1 << 20, 2))
    }

    fn split_in(scene: Scene, ordering: FrameOrdering, ring: &Ring) -> Self {
        let mut runs = Vec::new();
        let frame = SplitFrame {
            scene: &scene,
            glass: GlassForm::Fallback,
            surface: SURFACE,
            ordering,
        };
        let packed = pack_split(ring, 0, frame, None, |_, _| {}, &mut runs);
        Self::of(scene, packed, runs)
    }

    fn plain(scene: Scene) -> Self {
        let packed = pack_instances(
            &Ring::new(1 << 20, 2),
            0,
            &scene,
            GlassForm::Fallback,
            |_, _| {},
        );
        Self::of(scene, packed, Vec::new())
    }

    fn of(scene: Scene, packed: Packed, runs: Vec<Run>) -> Self {
        let mut routes = LineRoutes::new();
        routes.fill(&scene, SURFACE, packed.arrays[kind_index(Kind::Line)].1);
        Self {
            scene,
            packed,
            runs,
            routes,
        }
    }

    fn layout(&self) -> FrameLayout {
        FrameLayout::of(&self.packed)
    }

    /// The steps of the frame under the clamped set, with the given atlases.
    fn steps(&self, atlases: AtlasUse) -> Vec<Step> {
        self.steps_in(CLAMPED, atlases)
    }

    fn steps_in(&self, set: PipelineSet, atlases: AtlasUse) -> Vec<Step> {
        let plan = DrawPlan {
            layout: self.layout(),
            set,
            atlases,
            glass: GlassForm::Fallback,
            counts: self.packed.arrays.map(|(_, count)| count),
            runs: &self.runs,
            routes: &self.routes,
            textures: PictureTextures {
                pictures: &self.scene.pictures,
                held: SlotSet::new(),
            },
        };
        let mut steps = Vec::new();
        plan_draws(&plan, &self.scene.batches(), &mut |step| steps.push(step));
        steps
    }

    /// The steps of the frame under the clamped set with both atlases, the slots of `held`
    /// holding a texture, and what the plan found besides.
    fn steps_holding(&self, held: &[u32]) -> (Vec<Step>, PlannedFrame) {
        let mut slots = SlotSet::new();
        for &slot in held {
            slots.insert(TextureSlot::new(slot));
        }
        let plan = DrawPlan {
            layout: self.layout(),
            set: CLAMPED,
            atlases: BOTH,
            glass: GlassForm::Fallback,
            counts: self.packed.arrays.map(|(_, count)| count),
            runs: &self.runs,
            routes: &self.routes,
            textures: PictureTextures {
                pictures: &self.scene.pictures,
                held: slots,
            },
        };
        let mut steps = Vec::new();
        let planned = plan_draws(&plan, &self.scene.batches(), &mut |step| steps.push(step));
        (steps, planned)
    }
}

fn bind(pipeline: PipelineRef, array: usize) -> Step {
    Step::Bind { pipeline, array }
}

fn draw(range: Range<u32>) -> Step {
    Step::Draw {
        first: range.start,
        count: range.end - range.start,
    }
}

fn bases(steps: &[Step]) -> Vec<u32> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::GlyphBase(base) => Some(*base),
            _ => None,
        })
        .collect()
}

/// The ring slots the steps draw from `array`, in order.
fn drawn_slots(steps: &[Step], array: usize) -> Vec<u32> {
    let mut slots = Vec::new();
    let mut bound = None;
    for step in steps {
        match *step {
            Step::Bind { array, .. } => bound = Some(array),
            Step::Draw { first, count } if bound == Some(array) => {
                slots.extend(first..first + count);
            }
            Step::Draw { .. } | Step::GlyphBase(_) | Step::GlassBase(_) => {}
            Step::Texture(_) => {}
        }
    }
    slots
}

#[test]
fn depth_mode_records_pass_a_then_b() {
    let frame = Frame::split(cards_over_text(), FrameOrdering::Depth);
    assert_eq!(frame.layout(), FrameLayout::Depth);
    assert_eq!(frame.layout().pass(), RenderPassUse::ColourDepth);
    let steps = frame.steps(BOTH);
    let interiors = frame.packed.arrays[OPAQUE_ARRAY].1;
    assert_eq!(interiors, 3, "every card has an interior");
    // Pass A: every interior in one instanced draw, with the depth-writing flat pipeline.
    let pass_a = PipelineRef::Opaque(RenderPassUse::ColourDepth);
    assert_eq!(steps[..2], [bind(pass_a, OPAQUE_ARRAY), draw(0..interiors)]);
    // Pass B: every other bind is a depth-testing pipeline, and the pieces are drawn once.
    for step in &steps[2..] {
        let Step::Bind { pipeline, .. } = step else {
            continue;
        };
        assert!(
            matches!(pipeline, PipelineRef::PassB(_)),
            "pass B draws with {pipeline:?}"
        );
    }
    let pieces = frame.packed.arrays[QUADS].1;
    assert_eq!(drawn_slots(&steps, QUADS), (0..pieces).collect::<Vec<_>>());
}

#[test]
fn runs_mode_records_each_run_in_order() {
    let frame = Frame::split(cards_over_text(), FrameOrdering::Runs);
    assert_eq!(frame.layout(), FrameLayout::Runs);
    assert_eq!(frame.layout().pass(), RenderPassUse::ColourOnly);
    assert_eq!(frame.runs.len(), 2, "the glyph ends the first run");
    let (first, second) = (&frame.runs[0], &frame.runs[1]);
    let opaque = PipelineRef::Opaque(RenderPassUse::ColourOnly);
    let quads = PipelineRef::Kind(CLAMPED, Kind::Quad);
    let glyphs = PipelineRef::Kind(CLAMPED, Kind::Glyph);
    let expected = [
        bind(opaque, OPAQUE_ARRAY),
        draw(first.interiors.clone()),
        bind(quads, QUADS),
        draw(first.pieces.clone()),
        bind(glyphs, kind_index(Kind::Glyph)),
        draw(0..1),
        bind(opaque, OPAQUE_ARRAY),
        draw(second.interiors.clone()),
        bind(quads, QUADS),
        draw(second.pieces.clone()),
    ];
    assert_eq!(frame.steps(BOTH), expected);
}

#[test]
fn the_overflow_frame_uses_the_colour_pass() {
    // The split frame needs more than the slice holds; the frame as it was before fits.
    let ring = Ring::new(2048, 2);
    let frame = Frame::split_in(cards_over_text(), FrameOrdering::Depth, &ring);
    assert!(frame.packed.split_skipped, "the full-ring rule fired");
    assert_eq!(frame.layout(), FrameLayout::Plain);
    assert_eq!(frame.layout().pass(), RenderPassUse::ColourOnly);
    let steps = frame.steps(BOTH);
    let uses_opaque_or_pass_b = steps.iter().any(|step| {
        matches!(
            step,
            Step::Bind {
                pipeline: PipelineRef::Opaque(_) | PipelineRef::PassB(_),
                ..
            }
        )
    });
    assert!(!uses_opaque_or_pass_b, "{steps:?}");
    assert!(bases(&steps).is_empty(), "no number is pushed");
    // Each quad batch draws its own range of the quad array, as an unsplit frame does.
    assert_eq!(drawn_slots(&steps, QUADS), [0, 1, 2]);
}

#[test]
fn a_frame_not_split_is_plain() {
    for sequenced in [false, true] {
        let mut packed = Frame::plain(cards_over_text()).packed;
        packed.sequenced = sequenced;
        assert_eq!(FrameLayout::of(&packed), FrameLayout::Plain);
        packed.split_skipped = true;
        assert_eq!(FrameLayout::of(&packed), FrameLayout::Plain);
    }
}

/// A grey glyph batch, a colour glyph batch that no atlas can draw, then a grey glyph batch.
fn glyphs_around_a_colour_glyph() -> Scene {
    let mut scene = Scene::default();
    glyph(&mut scene, 0.0, 0.0);
    glyph(&mut scene, 50.0, 0.0);
    color_glyph(&mut scene, 100.0, 0.0);
    // Over the colour glyph: a new layer.
    glyph(&mut scene, 100.0, 0.0);
    scene
}

#[test]
fn a_skipped_colour_glyph_advances_the_glyph_base() {
    let frame = Frame::split(glyphs_around_a_colour_glyph(), FrameOrdering::Depth);
    let batches = frame.scene.batches();
    assert_eq!(
        batches.iter().map(|b| b.kind).collect::<Vec<_>>(),
        [Kind::Glyph, Kind::ColorGlyph, Kind::Glyph]
    );
    // Numbers: the first glyph batch 1, the colour glyph 2, the last glyph batch 3.
    let atlases = AtlasUse {
        grey: true,
        color: false,
    };
    assert_eq!(bases(&frame.steps(atlases)), [1, 3]);
    assert_eq!(bases(&frame.steps(BOTH)), [1, 3]);
}

#[test]
fn each_glyph_batch_pushes_its_base() {
    let frame = Frame::split(glyphs_around_a_colour_glyph(), FrameOrdering::Depth);
    let atlases = AtlasUse {
        grey: true,
        color: false,
    };
    // The colour glyph batch binds nothing, so the grey glyph pipeline stays bound: the second
    // batch's number is pushed with no bind in front of it.
    let glyphs = PipelineRef::PassB(Kind::Glyph);
    let g = kind_index(Kind::Glyph);
    let steps = frame.steps(atlases);
    let pushes: Vec<&Step> = steps
        .iter()
        .skip_while(|s| **s != bind(glyphs, g))
        .collect();
    assert_eq!(
        pushes,
        [
            &bind(glyphs, g),
            &Step::GlyphBase(1),
            &draw(0..2),
            &Step::GlyphBase(3),
            &draw(2..3),
        ]
    );
}

#[test]
fn a_glass_batch_draws_its_fallback_quads() {
    let scene = || {
        let mut scene = Scene::default();
        opaque(&mut scene, 0.0, 0.0, 50.0);
        for x in [0.0, 120.0] {
            scene.push_glass(crate::test_support::glass_at(rect(x, 100.0, 100.0, 40.0)));
        }
        opaque(&mut scene, 10.0, 110.0, 20.0);
        scene
    };
    let glass = kind_index(Kind::Glass);
    let frame = Frame::plain(scene());
    let kinds: Vec<Kind> = frame.scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Glass, Kind::Quad]);
    // The quad pipeline over the glass array, between the quad batches.
    let quads = PipelineRef::Kind(CLAMPED, Kind::Quad);
    assert_eq!(
        frame.steps(BOTH),
        [
            bind(quads, QUADS),
            draw(0..1),
            bind(quads, glass),
            draw(0..2),
            bind(quads, QUADS),
            draw(1..2),
        ]
    );
    // The split layouts draw it whole, between the runs, with the quad pipeline of their pass.
    for (ordering, quads) in [
        (FrameOrdering::Runs, quads),
        (FrameOrdering::Depth, PipelineRef::PassB(Kind::Quad)),
    ] {
        let steps = Frame::split(scene(), ordering).steps(BOTH);
        let at = steps.iter().position(|s| *s == bind(quads, glass));
        let at = at.unwrap_or_else(|| panic!("{ordering:?}: no glass in {steps:?}"));
        assert_eq!(steps[at + 1], draw(0..2), "{ordering:?}");
        let before = |s: &&Step| matches!(s, Step::Bind { array, .. } if *array == QUADS);
        assert!(steps[..at].iter().any(|s| before(&s)), "{ordering:?}");
        assert!(steps[at..].iter().any(|s| before(&s)), "{ordering:?}");
    }
}

#[test]
fn cost_draws_equal_the_plan_around_glass() {
    // A glass surface ends the open run in the packer and in the cost, so the quads on either
    // side of it are two runs: pass A's draw and one draw for each run's strips with depth, two
    // draws for each run without, and the glass's own.
    let scene = || {
        let mut scene = Scene::default();
        opaque(&mut scene, 0.0, 0.0, 120.0);
        scene.push_glass(crate::test_support::glass_at(rect(0.0, 200.0, 100.0, 40.0)));
        opaque(&mut scene, 200.0, 0.0, 120.0);
        scene
    };
    let depth = RendererConfig::new();
    let runs = depth.with_lab_override(true).with_depth(false);
    for (ordering, config, expected) in [
        (FrameOrdering::Depth, depth, 4),
        (FrameOrdering::Runs, runs, 5),
    ] {
        let steps = Frame::split(scene(), ordering).steps(BOTH);
        let planned = steps.iter().filter(|s| matches!(s, Step::Draw { .. }));
        assert_eq!(planned.count(), expected, "{ordering:?}: the plan");
        let cost = scene().cost_for(SURFACE, &config);
        assert_eq!(cost.draws, expected, "{ordering:?}: the cost");
    }
}

#[test]
fn a_picture_batch_takes_its_own_number() {
    let mut scene = Scene::default();
    glyph(&mut scene, 0.0, 0.0);
    // Over the glyph: a new layer, with the next glyph in it.
    scene.push_picture(crate::scene::Picture {
        bounds: rect(0.0, 0.0, 8.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 12.0),
        radii: [0.0; 4],
        opacity: 255,
        texture: crate::backend::TextureSlot::new(0),
        generation: 0,
        opaque: true,
        secret: false,
    });
    glyph(&mut scene, 50.0, 0.0);
    let frame = Frame::split(scene, FrameOrdering::Depth);
    let kinds: Vec<Kind> = frame.scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Glyph, Kind::Picture, Kind::Glyph]);
    let (steps, _) = frame.steps_holding(&[0]);
    assert_eq!(
        drawn_slots(&steps, kind_index(Kind::Picture)),
        [0],
        "{steps:?}"
    );
    // The picture takes number 2, so the glyph batch after it takes 3.
    assert_eq!(bases(&steps), [1, 3]);
}

#[test]
fn glyph_bases_are_pushed_only_with_depth() {
    let runs = Frame::split(glyphs_around_a_colour_glyph(), FrameOrdering::Runs);
    assert!(bases(&runs.steps(BOTH)).is_empty());
    assert!(bases(&Frame::plain(glyphs_around_a_colour_glyph()).steps(BOTH)).is_empty());
}

#[test]
fn a_split_quad_batch_maps_through_its_runs() {
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let frame = Frame::split(cards_over_text(), ordering);
        let batches = frame.scene.batches();
        let quad_batches: Vec<_> = batches.iter().filter(|b| b.kind == Kind::Quad).collect();
        assert_eq!(quad_batches.len(), 2);
        // The scene's quad ranges are not slots of the quad array.
        let (first, second) = (&frame.runs[0], &frame.runs[1]);
        assert_ne!(quad_batches[0].range, first.pieces);
        let drawn = drawn_slots(&frame.steps(BOTH), QUADS);
        let expected: Vec<u32> = first.pieces.clone().chain(second.pieces.clone()).collect();
        assert_eq!(drawn, expected, "{ordering:?}");
    }
}

#[test]
fn a_run_into_the_next_batch_draws_once() {
    // Two quad batches with nothing between them are one run.
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 100.0);
    scene.new_layer();
    opaque(&mut scene, 200.0, 0.0, 100.0);
    let frame = Frame::split(scene, FrameOrdering::Runs);
    assert_eq!(frame.runs.len(), 1);
    assert_eq!(frame.scene.batches().len(), 2);
    let drawn = drawn_slots(&frame.steps(BOTH), QUADS);
    assert_eq!(drawn, frame.runs[0].pieces.clone().collect::<Vec<_>>());
}

#[test]
fn a_quad_with_no_piece_draws_nothing() {
    // A quad drawn whole by the unsplit path is one piece; a run with no piece binds nothing.
    let mut scene = Scene::default();
    quad(&mut scene, rect(0.0, 0.0, 100.0, 100.0), 255);
    let mut frame = Frame::split(scene, FrameOrdering::Runs);
    frame.runs[0].pieces = 0..0;
    let steps = frame.steps(BOTH);
    assert!(drawn_slots(&steps, QUADS).is_empty(), "{steps:?}");
}

/// Pushes two lines under one clip: one inside it, one crossing it.
fn push_lines_in_and_across_a_clip(scene: &mut Scene) {
    scene.push_clip(rect(0.0, 0.0, 50.0, 50.0));
    let line = |from, to| Line {
        from,
        to,
        width: 2.0,
        color: WHITE,
    };
    scene.push_line(line([10.0, 20.0], [30.0, 20.0]));
    scene.push_line(line([10.0, 30.0], [200.0, 30.0]));
    scene.pop_clip();
}

/// Two lines in one batch under one clip: one inside it, one crossing it.
fn lines_in_and_across_a_clip() -> Scene {
    let mut scene = Scene::default();
    push_lines_in_and_across_a_clip(&mut scene);
    scene
}

/// A glyph batch, then (in a second layer) a batch of two lines and a glyph batch. The numbers:
/// the first glyph batch 1, the lines 2 and 3, the second glyph batch 4.
fn glyph_lines_glyph() -> Scene {
    let mut scene = Scene::default();
    glyph(&mut scene, 0.0, 100.0);
    scene.new_layer();
    push_lines_in_and_across_a_clip(&mut scene);
    glyph(&mut scene, 300.0, 300.0);
    scene
}

#[test]
fn a_line_batch_advances_the_glyph_base() {
    let frame = Frame::split(glyph_lines_glyph(), FrameOrdering::Depth);
    let kinds: Vec<Kind> = frame.scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Glyph, Kind::Line, Kind::Glyph]);
    assert_eq!(bases(&frame.steps(BOTH)), [1, 4]);
}

#[test]
fn a_batch_cut_to_nothing_advances_the_base() {
    // Two lines, then a glyph in one layer. The ring kept no line, so the line batch draws
    // nothing; it still used the numbers 1 and 2.
    let mut scene = lines_in_and_across_a_clip();
    glyph(&mut scene, 300.0, 300.0);
    let mut frame = Frame::split(scene, FrameOrdering::Depth);
    assert_eq!(bases(&frame.steps(BOTH)), [3]);
    frame.packed.arrays[kind_index(Kind::Line)].1 = 0;
    let steps = frame.steps(BOTH);
    assert!(drawn_slots(&steps, kind_index(Kind::Line)).is_empty());
    assert_eq!(bases(&steps), [3]);
}

#[test]
fn a_run_spanning_two_batches_keeps_numbers() {
    // The second quad batch draws nothing (its run began in the first), and the glyph after it
    // still counts from the numbers of both.
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 100.0);
    scene.new_layer();
    opaque(&mut scene, 200.0, 0.0, 100.0);
    glyph(&mut scene, 300.0, 300.0);
    let frame = Frame::split(scene, FrameOrdering::Depth);
    assert_eq!(bases(&frame.steps(BOTH)), [3]);
}

#[test]
fn lines_draw_by_route_in_every_pass() {
    let inside = |pass| PipelineRef::Line(LineRoute::WithoutClipTest, pass);
    let across = |pass| PipelineRef::Line(LineRoute::WithClipTest, pass);
    let line = kind_index(Kind::Line);
    let colour = RenderPassUse::ColourOnly;
    let plain = Frame::plain(lines_in_and_across_a_clip());
    assert_eq!(
        plain.steps(BOTH),
        [
            bind(inside(colour), line),
            draw(0..1),
            bind(across(colour), line),
            draw(1..2)
        ]
    );
    let depth = Frame::split(lines_in_and_across_a_clip(), FrameOrdering::Depth);
    let pass = RenderPassUse::ColourDepth;
    assert_eq!(
        depth.steps(BOTH),
        [
            bind(inside(pass), line),
            draw(0..1),
            bind(across(pass), line),
            draw(1..2)
        ]
    );
}

#[test]
fn a_plain_frame_draws_what_the_ring_kept() {
    // The batches cover 3 quads; the ring kept 2.
    let mut frame = Frame::plain(cards_over_text());
    frame.packed.arrays[QUADS].1 = 2;
    let steps = frame.steps(BOTH);
    assert_eq!(drawn_slots(&steps, QUADS), [0, 1]);
}

#[test]
fn a_glyph_without_its_atlas_is_not_drawn() {
    let frame = Frame::plain(glyphs_around_a_colour_glyph());
    let none = AtlasUse {
        grey: false,
        color: false,
    };
    assert!(frame.steps(none).is_empty());
    let grey_only = AtlasUse {
        grey: true,
        color: false,
    };
    let steps = frame.steps(grey_only);
    assert_eq!(drawn_slots(&steps, kind_index(Kind::Glyph)), [0, 1, 2]);
    assert!(drawn_slots(&steps, kind_index(Kind::ColorGlyph)).is_empty());
}

#[test]
fn a_depth_frame_takes_full_damage() {
    let region = PassPlan::Load(Region::EMPTY);
    assert_eq!(FrameLayout::Depth.pass_plan(region), PassPlan::Clear);
    assert_eq!(FrameLayout::Plain.pass_plan(region), region);
    assert_eq!(FrameLayout::Runs.pass_plan(region), region);
}

#[test]
fn the_sequence_base_sits_at_byte_16() {
    // Two `vec2<f32>` (8 bytes each) come before it in the push constant block.
    let block = "viewport: vec2<f32>,\n    atlas_size: vec2<f32>,\n    sequence_base: u32,";
    assert!(crate::test_support::COMMON_WGSL.contains(block));
    assert_eq!(SEQUENCE_BASE_OFFSET, 16);
}

const USERS: [LabUser; 3] = [LabUser::Replay, LabUser::Readback, LabUser::Partial];

#[test]
fn replay_draws_depth_frames() {
    // With a lab depth pass, replay draws a depth frame.
    assert!(lab_passes_run(
        LabUser::Replay,
        true,
        FrameLayout::Depth,
        true
    ));
}

#[test]
fn the_partial_check_never_draws_depth_frames() {
    // A depth frame takes the whole surface, so comparing it with a full redraw would compare two
    // full redraws and always pass: the check refuses it, with or without a lab depth pass.
    for lab_depth in [true, false] {
        assert!(!lab_passes_run(
            LabUser::Partial,
            true,
            FrameLayout::Depth,
            lab_depth
        ));
    }
    // A runs frame keeps its region, so the check draws it.
    assert!(lab_passes_run(
        LabUser::Partial,
        true,
        FrameLayout::Runs,
        true
    ));
}

#[test]
fn the_readback_checks_never_draw_depth_frames() {
    // They compare two colour-only pipeline sets, which have no depth variants.
    for lab_depth in [true, false] {
        assert!(!lab_passes_run(
            LabUser::Readback,
            true,
            FrameLayout::Depth,
            lab_depth
        ));
    }
}

#[test]
fn a_depth_frame_needs_the_lab_depth_pass() {
    for user in USERS {
        assert!(
            !lab_passes_run(user, true, FrameLayout::Depth, false),
            "{user:?}"
        );
    }
}

#[test]
fn colour_frames_run_the_lab_in_both_modes() {
    for user in USERS {
        for lab_depth in [true, false] {
            for layout in [FrameLayout::Plain, FrameLayout::Runs] {
                assert!(lab_passes_run(user, true, layout, lab_depth), "{user:?}");
                // Not the app's own frame: never.
                assert!(!lab_passes_run(user, false, layout, lab_depth), "{user:?}");
            }
        }
    }
}

#[test]
fn each_lab_user_runs_by_its_own_gate() {
    let users = lab_users_run;
    let all = LabUsers {
        replay: true,
        readback: true,
        partial: true,
        opaque: true,
    };
    let none = LabUsers {
        replay: false,
        readback: false,
        partial: false,
        opaque: false,
    };
    // A colour frame of the app runs every user, with or without a lab depth pass.
    for layout in [FrameLayout::Plain, FrameLayout::Runs] {
        for lab_depth in [true, false] {
            assert_eq!(users(true, layout, lab_depth), all, "{layout:?}");
            assert_eq!(users(false, layout, lab_depth), none, "{layout:?}");
        }
    }
    // A depth frame: replay with a lab depth pass, never the readback checks or the partial check
    // (a depth frame has no region to compare); the opaque check packs its own frames, so it
    // runs with or without a lab depth pass.
    let drawn = LabUsers {
        readback: false,
        partial: false,
        ..all
    };
    assert_eq!(users(true, FrameLayout::Depth, true), drawn);
    let opaque_only = LabUsers {
        opaque: true,
        ..none
    };
    assert_eq!(users(true, FrameLayout::Depth, false), opaque_only);
    assert_eq!(users(false, FrameLayout::Depth, true), none);
}

#[test]
fn the_opaque_check_runs_on_every_app_frame() {
    for layout in [FrameLayout::Plain, FrameLayout::Runs, FrameLayout::Depth] {
        for lab_depth in [true, false] {
            let run = |app_frame| lab_passes_run(LabUser::Opaque, app_frame, layout, lab_depth);
            assert!(run(true), "{layout:?} lab_depth={lab_depth}");
            // The retention check's marker, held and copy frames are not the app's.
            assert!(!run(false), "{layout:?} lab_depth={lab_depth}");
        }
    }
}

#[test]
fn the_opaque_path_needs_numbers_flat_and_clamped() {
    assert!(opaque_path_ready(true, true, CLAMPED));
    assert!(!opaque_path_ready(false, true, CLAMPED), "no numbering");
    assert!(!opaque_path_ready(true, false, CLAMPED), "no flat pipeline");
    for set in [PipelineSet::Interpolated, PipelineSet::Position] {
        assert!(!opaque_path_ready(true, true, set), "{set:?}");
    }
}

#[test]
fn the_opaque_check_never_counts_a_skipped_frame() {
    // It is never skipped for a layout, so a live opaque check has no skip warning to count.
    for layout in [FrameLayout::Plain, FrameLayout::Runs, FrameLayout::Depth] {
        assert!(!skipped_for_layout(
            skipped(true, layout, LabFeatures::default()),
            LabUser::Opaque
        ));
    }
}

fn skipped(app_frame: bool, layout: FrameLayout, lab: LabFeatures) -> SkippedFrame {
    SkippedFrame {
        app_frame,
        layout,
        lab,
        noted: false,
        replay_noted: false,
    }
}

#[test]
fn a_skipped_frame_counts_one_check_warning() {
    let depth = FrameLayout::Depth;
    let readback = LabFeatures {
        readback: true,
        ..LabFeatures::default()
    };
    let partial = LabFeatures {
        partial: true,
        ..LabFeatures::default()
    };
    // A readback check refuses a depth frame whatever the lab has.
    assert!(skip_counts_warning(skipped(true, depth, readback)));
    let with_depth = LabFeatures {
        depth: true,
        ..readback
    };
    assert!(skip_counts_warning(skipped(true, depth, with_depth)));
    // The partial check refuses it too, with or without a lab depth pass: a depth frame is a full
    // redraw, so the check would compare it with itself.
    assert!(skip_counts_warning(skipped(true, depth, partial)));
    let partial_with_depth = LabFeatures {
        depth: true,
        ..partial
    };
    assert!(skip_counts_warning(skipped(
        true,
        depth,
        partial_with_depth
    )));
    // Once.
    let mut frame = skipped(true, depth, readback);
    frame.noted = true;
    assert!(!skip_counts_warning(frame));
    // A lab that only replays has no check to refuse.
    let replay = LabFeatures {
        replay: true,
        ..LabFeatures::default()
    };
    assert!(!skip_counts_warning(skipped(true, depth, replay)));
    // A frame the lab draws, or one that is not the app's, is not skipped for its layout.
    for layout in [FrameLayout::Runs, FrameLayout::Plain] {
        assert!(!skip_counts_warning(skipped(true, layout, readback)));
    }
    assert!(!skip_counts_warning(skipped(false, depth, readback)));
}

#[test]
fn a_skipped_frame_counts_one_warning_for_replay() {
    let (depth, runs, plain) = (FrameLayout::Depth, FrameLayout::Runs, FrameLayout::Plain);
    let replay = LabFeatures {
        replay: true,
        ..LabFeatures::default()
    };
    // A lab that replays and has no depth pass counts the depth frame it cannot time, once.
    assert!(replay_skip_counts_warning(skipped(true, depth, replay)));
    let mut frame = skipped(true, depth, replay);
    frame.replay_noted = true;
    assert!(!replay_skip_counts_warning(frame));
    // With a depth pass replay draws the frame.
    let drawn = LabFeatures {
        depth: true,
        ..replay
    };
    assert!(!replay_skip_counts_warning(skipped(true, depth, drawn)));
    // A lab with no replay has nothing to refuse.
    let none = LabFeatures::default();
    assert!(!replay_skip_counts_warning(skipped(true, depth, none)));
    // A frame replay draws, or one that is not the app's, is not skipped for its layout.
    assert!(!replay_skip_counts_warning(skipped(true, runs, replay)));
    assert!(!replay_skip_counts_warning(skipped(true, plain, replay)));
    assert!(!replay_skip_counts_warning(skipped(false, depth, replay)));
}

#[test]
fn a_run_past_the_kept_count_is_held() {
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let mut frame = Frame::split(cards_over_text(), ordering);
        let kept = frame.packed.arrays[QUADS].1;
        assert!(kept > 2);
        // The ring kept 2 pieces and 1 interior; the runs name more.
        frame.packed.arrays[QUADS].1 = 2;
        frame.packed.arrays[OPAQUE_ARRAY].1 = 1;
        let steps = frame.steps(BOTH);
        let pieces = drawn_slots(&steps, QUADS);
        let interiors = drawn_slots(&steps, OPAQUE_ARRAY);
        assert!(pieces.iter().all(|slot| *slot < 2), "{ordering:?}");
        assert!(interiors.iter().all(|slot| *slot < 1), "{ordering:?}");
        // Nothing is drawn from an array the ring kept none of.
        frame.packed.arrays[QUADS].1 = 0;
        frame.packed.arrays[OPAQUE_ARRAY].1 = 0;
        let steps = frame.steps(BOTH);
        assert!(drawn_slots(&steps, QUADS).is_empty(), "{ordering:?}");
        assert!(drawn_slots(&steps, OPAQUE_ARRAY).is_empty(), "{ordering:?}");
    }
}

#[test]
fn each_packing_gives_its_layout() {
    let ring = Ring::new(1 << 20, 2);
    let scene = cards_over_text();
    for (packing, split, sequenced) in [
        (Packing::Split(FrameOrdering::Depth), true, true),
        (Packing::Split(FrameOrdering::Runs), true, false),
        (Packing::Plain, false, false),
    ] {
        for tracked in [false, true] {
            let mut tracker = DamageTracker::new();
            let facts = FrameFacts {
                surface: SURFACE,
                clear: WHITE,
                atlas_uploaded: false,
            };
            let tracking = tracked.then_some((&mut tracker, facts));
            let request = PackRequest {
                ring: &ring,
                frame: 0,
                scene: &scene,
                glass: GlassForm::Fallback,
                packing,
                surface: SURFACE,
            };
            let packed = pack_frame(request, tracking, |_, _| {}, &mut Vec::new());
            assert_eq!(
                (packed.split, packed.sequenced, packed.damage.is_some()),
                (split, sequenced, tracked),
                "{packing:?}"
            );
        }
    }
}

/// One of each kind, apart from one another: one layer, five batches.
fn one_of_each_kind() -> Scene {
    let mut scene = Scene::default();
    scene.push_shadow(Shadow {
        bounds: rect(0.0, 0.0, 50.0, 50.0),
        radius: 4.0,
        blur: 2.0,
        color: WHITE,
    });
    quad(&mut scene, rect(100.0, 0.0, 50.0, 50.0), 100);
    scene.push_line(Line {
        from: [200.0, 10.0],
        to: [260.0, 10.0],
        width: 2.0,
        color: WHITE,
    });
    glyph(&mut scene, 300.0, 0.0);
    color_glyph(&mut scene, 350.0, 0.0);
    scene
}

#[test]
fn a_plain_frame_binds_each_sets_pipeline() {
    let frame = Frame::plain(one_of_each_kind());
    for set in [PipelineSet::Interpolated, PipelineSet::Position] {
        let expected: Vec<Step> = [
            Kind::Shadow,
            Kind::Quad,
            Kind::Line,
            Kind::Glyph,
            Kind::ColorGlyph,
        ]
        .into_iter()
        .flat_map(|kind| {
            [
                bind(PipelineRef::Kind(set, kind), kind_index(kind)),
                draw(0..1),
            ]
        })
        .collect();
        assert_eq!(frame.steps_in(set, BOTH), expected, "{set:?}");
    }
    // The clamped set routes the line by its clip, in the colour-only pass.
    let steps = frame.steps_in(PipelineSet::Clamped, BOTH);
    let line = steps.iter().find_map(|step| match step {
        Step::Bind {
            pipeline: PipelineRef::Line(_, pass),
            ..
        } => Some(*pass),
        _ => None,
    });
    assert_eq!(line, Some(RenderPassUse::ColourOnly));
    assert_eq!(steps.len(), 10);
}

fn ask(sequence_numbers: bool, split: bool, depth: bool) -> PackingAsk {
    PackingAsk {
        sequence_numbers,
        split,
        depth,
    }
}

#[test]
fn packing_follows_the_device_and_the_numbers() {
    let fits = || true;
    let past = || false;
    assert_eq!(
        choose_packing(ask(true, true, true), fits),
        Packing::Split(FrameOrdering::Depth)
    );
    // A frame past the limit is split in runs.
    assert_eq!(
        choose_packing(ask(true, true, true), past),
        Packing::Split(FrameOrdering::Runs)
    );
    // A device without depth splits in runs and asks no number.
    assert_eq!(
        choose_packing(ask(true, true, false), fits),
        Packing::Split(FrameOrdering::Runs)
    );
    assert_eq!(
        choose_packing(ask(false, true, true), fits),
        Packing::Split(FrameOrdering::Runs)
    );
    // Not split: plain, whatever the config asked.
    assert_eq!(
        choose_packing(ask(true, false, false), fits),
        Packing::Plain
    );
    assert_eq!(
        choose_packing(ask(false, false, false), fits),
        Packing::Plain
    );
}

#[test]
fn an_unsplit_frame_takes_no_numbers() {
    // The frames that are not the app's own (the retention check's marker, held and copy frames)
    // are not split and draw plain: nothing reads their numbers, so none are packed and the
    // limit is not counted against them, in runs and with depth alike.
    for depth in [false, true] {
        let asked = Cell::new(0);
        let packing = choose_packing(ask(true, false, depth), || {
            asked.set(asked.get() + 1);
            false
        });
        assert_eq!(packing, Packing::Plain, "depth {depth}");
        assert_eq!(asked.get(), 0, "depth {depth}");
    }
}

#[test]
fn numbers_are_checked_once_or_not_at_all() {
    for (sequence_numbers, split, depth, expected) in [
        (true, true, true, 1),
        (true, false, false, 0),
        (true, true, false, 0),
        (false, true, true, 0),
        (false, false, false, 0),
    ] {
        let asked = Cell::new(0);
        choose_packing(ask(sequence_numbers, split, depth), || {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), expected, "{sequence_numbers} {split} {depth}");
    }
}

/// Two quad layers with nothing between them: one run over two batches.
fn adjacent_quad_layers() -> Scene {
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 100.0);
    scene.new_layer();
    opaque(&mut scene, 200.0, 0.0, 100.0);
    scene
}

/// A quad whose interior covers the strips of the quad before it: an overlap ends the run.
fn overlapping_cards() -> Scene {
    let mut scene = Scene::default();
    opaque(&mut scene, 0.0, 0.0, 100.0);
    opaque(&mut scene, 50.0, 50.0, 100.0);
    scene
}

#[test]
fn the_cost_model_draws_what_the_plan_draws() {
    use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
    let depth = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::OpaquePath, StageChoice::On);
    let runs = depth.with_lab_override(true).with_depth(false);
    type MakeScene = fn() -> Scene;
    let scenes: [(&str, MakeScene, usize); 3] = [
        ("stacked", cards_over_text, 2),
        ("adjacent layers", adjacent_quad_layers, 1),
        ("overlap", overlapping_cards, 2),
    ];
    for (name, scene, runs_in_runs) in scenes {
        for (ordering, config) in [(FrameOrdering::Depth, &depth), (FrameOrdering::Runs, &runs)] {
            let frame = Frame::split(scene(), ordering);
            let drawn = frame
                .steps(BOTH)
                .iter()
                .filter(|step| matches!(step, Step::Draw { .. }))
                .count();
            let modelled = frame.scene.cost_for(SURFACE, config).draws;
            assert_eq!(modelled, drawn, "{name} in {ordering:?}");
            if ordering == FrameOrdering::Runs {
                // The scene is what its name says: the runs the packer closed.
                assert_eq!(frame.runs.len(), runs_in_runs, "{name}");
            }
        }
    }
}

#[test]
fn a_glass_batch_splits_by_layer_and_form() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    use crate::scene::Glass;
    use crate::test_support::glass_at;
    // Five surfaces of one batch: two apart, one that only falls back, one apart from all, and one
    // that reads the first, so that it has a layer of its own.
    let mut scene = Scene::default();
    for (bounds, fallback_only) in [
        (rect(0.0, 0.0, 60.0, 30.0), false),
        (rect(300.0, 0.0, 60.0, 30.0), false),
        (rect(0.0, 300.0, 60.0, 30.0), true),
        (rect(300.0, 700.0, 60.0, 30.0), false),
        (rect(0.0, 40.0, 60.0, 30.0), false),
    ] {
        scene.push_glass(Glass {
            fallback_only,
            ..glass_at(bounds)
        });
    }
    assert_eq!(scene.batches().len(), 1);
    let facts = FrameFacts {
        surface: SURFACE,
        clear: WHITE,
        atlas_uploaded: false,
    };
    let mut glass = GlassPlan::new();
    glass.make(
        (&scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    let form = GlassForm::Pass(&glass);
    let steps = |counts: [u32; ARRAYS], layout: FrameLayout| {
        let routes = LineRoutes::new();
        let plan = DrawPlan {
            layout,
            set: CLAMPED,
            atlases: BOTH,
            glass: form,
            counts,
            runs: &[],
            routes: &routes,
            textures: PictureTextures {
                pictures: &scene.pictures,
                held: SlotSet::new(),
            },
        };
        let mut steps = Vec::new();
        plan_draws(&plan, &scene.batches(), &mut |step| steps.push(step));
        steps
    };
    let packed = pack_instances(&Ring::new(1 << 20, 2), 0, &scene, form, |_, _| {});
    let counts = packed.arrays.map(|(_, count)| count);
    let quads = PipelineRef::Kind(CLAMPED, Kind::Quad);
    let placed = |layer| bind(PipelineRef::Glass { layer }, PLACED_GLASS_ARRAY);
    let fallback = bind(quads, kind_index(Kind::Glass));
    assert_eq!(
        steps(counts, FrameLayout::Plain),
        [
            placed(0),
            draw(0..2),
            fallback,
            draw(2..3),
            placed(0),
            draw(2..3),
            placed(1),
            draw(3..4),
        ]
    );
    // A surface whose slot the ring dropped is drawn as its fallback.
    let mut cut = counts;
    cut[PLACED_GLASS_ARRAY] = 2;
    assert_eq!(
        steps(cut, FrameLayout::Runs),
        [placed(0), draw(0..2), fallback, draw(2..5)]
    );
    // The depth pass has a glass pipeline of its own. The batch's five surfaces are numbered 1 to 5, and
    // each run pushes what its slots add to for their numbers.
    let placed = |layer| bind(PipelineRef::GlassPassB { layer }, PLACED_GLASS_ARRAY);
    let fallback = bind(PipelineRef::PassB(Kind::Quad), kind_index(Kind::Glass));
    assert_eq!(
        steps(counts, FrameLayout::Depth),
        [
            placed(0),
            Step::GlassBase(1),
            draw(0..2),
            fallback,
            draw(2..3),
            placed(0),
            Step::GlassBase(2),
            draw(2..3),
            placed(1),
            Step::GlassBase(2),
            draw(3..4),
        ]
    );
    assert_eq!(
        steps(cut, FrameLayout::Depth),
        [
            placed(0),
            Step::GlassBase(1),
            draw(0..2),
            fallback,
            draw(2..5)
        ]
    );
}

#[test]
fn a_depth_frame_pushes_the_stamped_numbers() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    use crate::instances::{GlassInstance, PLACED_GLASS_SEQUENCE};
    // Surfaces over one another between other primitives, one a fallback.
    let scene = crate::test_support::glass_page(true);
    let surface = Size { w: 96, h: 96 };
    let facts = FrameFacts {
        surface,
        clear: WHITE,
        atlas_uploaded: false,
    };
    let mut glass = GlassPlan::new();
    glass.make(
        (&scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    let form = GlassForm::Pass(&glass);
    let mut bytes = vec![0; 1 << 20];
    let mut runs = Vec::new();
    let split = SplitFrame {
        scene: &scene,
        glass: form,
        surface,
        ordering: FrameOrdering::Depth,
    };
    let write = |at: u64, data: &[u8]| {
        bytes[at as usize..][..data.len()].copy_from_slice(data);
    };
    let packed = pack_split(&Ring::new(1 << 20, 1), 0, split, None, write, &mut runs);
    let (start, count) = packed.arrays[PLACED_GLASS_ARRAY];
    let stamped: Vec<u32> = (0..count as usize)
        .map(|slot| {
            let at = start as usize + slot * size_of::<GlassInstance>() + PLACED_GLASS_SEQUENCE;
            u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
        })
        .collect();
    let routes = LineRoutes::new();
    let plan = DrawPlan {
        layout: FrameLayout::Depth,
        set: CLAMPED,
        atlases: BOTH,
        glass: form,
        counts: packed.arrays.map(|(_, count)| count),
        runs: &runs,
        routes: &routes,
        textures: PictureTextures {
            pictures: &scene.pictures,
            held: SlotSet::new(),
        },
    };
    let (mut in_pass_b, mut base, mut drawn) = (false, None, Vec::new());
    plan_draws(&plan, &scene.batches(), &mut |step| match step {
        Step::Bind { pipeline, .. } => {
            in_pass_b = matches!(pipeline, PipelineRef::GlassPassB { .. });
        }
        Step::GlassBase(pushed) => base = Some(pushed),
        Step::Draw { first, count } if in_pass_b => {
            let base = base.take().expect("a push for each run");
            drawn.extend((first..first + count).map(|slot| (slot, base.wrapping_add(slot))));
        }
        _ => {}
    });
    assert_eq!(drawn.len(), 3, "the surfaces drawn as glass");
    for (slot, number) in drawn {
        assert_eq!(number, stamped[slot as usize], "slot {slot}");
        assert!(number > 0);
    }
}

/// A picture of slot `slot`, an 8 px square at (`x`, `y`).
fn picture(scene: &mut Scene, x: f32, y: f32, slot: u32) {
    scene.push_picture(crate::scene::Picture {
        bounds: rect(x, y, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: false,
        secret: false,
    });
}

/// A quad, then pictures of `slots` side by side over it: one picture batch.
fn pictures_over_a_card(slots: &[u32]) -> Scene {
    let mut scene = Scene::default();
    quad(&mut scene, rect(0.0, 0.0, 200.0, 20.0), 255);
    for (i, &slot) in slots.iter().enumerate() {
        picture(&mut scene, 10.0 * i as f32, 0.0, slot);
    }
    scene
}

const PICTURES: usize = Kind::Picture.index();

fn picture_bind() -> Step {
    bind(PipelineRef::Kind(CLAMPED, Kind::Picture), PICTURES)
}

/// The steps from the picture batch's bind on.
fn from_picture_bind(steps: &[Step]) -> &[Step] {
    let at = steps.iter().position(|step| *step == picture_bind());
    at.map_or(&[], |at| &steps[at..])
}

#[test]
fn a_slot_change_splits_the_batch() {
    let frame = Frame::plain(pictures_over_a_card(&[1, 1, 2]));
    let kinds: Vec<Kind> = frame.scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Picture]);
    let (steps, planned) = frame.steps_holding(&[1, 2]);
    assert_eq!(
        from_picture_bind(&steps),
        [
            picture_bind(),
            Step::Texture(TextureSlot::new(1)),
            draw(0..2),
            Step::Texture(TextureSlot::new(2)),
            draw(2..3),
        ],
        "{steps:?}"
    );
    assert_eq!(planned, PlannedFrame::default());
}

#[test]
fn one_slot_draws_in_one_run() {
    let frame = Frame::plain(pictures_over_a_card(&[4, 4, 4]));
    let (steps, planned) = frame.steps_holding(&[4]);
    assert_eq!(
        from_picture_bind(&steps),
        [
            picture_bind(),
            Step::Texture(TextureSlot::new(4)),
            draw(0..3)
        ],
        "{steps:?}"
    );
    assert_eq!(planned.warning(), None);
}

#[test]
fn a_missing_slot_draws_nothing_and_warns_once() {
    let mut scene = pictures_over_a_card(&[3, 1, 3]);
    // Over the pictures: a glyph, then a second picture batch with slot 3 again.
    glyph(&mut scene, 0.0, 0.0);
    picture(&mut scene, 0.0, 0.0, 3);
    let frame = Frame::plain(scene);
    let kinds: Vec<Kind> = frame.scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Quad, Kind::Picture, Kind::Glyph, Kind::Picture]
    );
    let (steps, planned) = frame.steps_holding(&[1]);
    assert_eq!(drawn_slots(&steps, PICTURES), [1], "{steps:?}");
    let textures: Vec<Step> = steps
        .iter()
        .copied()
        .filter(|step| matches!(step, Step::Texture(_)))
        .collect();
    assert_eq!(textures, [Step::Texture(TextureSlot::new(1))]);
    let missing: Vec<u32> = planned
        .missing_pictures
        .iter()
        .map(TextureSlot::index)
        .collect();
    assert_eq!(missing, [3], "slot 3 is marked once for its three pictures");
    assert_eq!(planned.warning(), Some(WARN_PICTURE_MISSING));
}

#[test]
fn a_frame_with_every_texture_has_no_warning() {
    let frame = Frame::plain(pictures_over_a_card(&[0, 127]));
    let (steps, planned) = frame.steps_holding(&[0, 127]);
    assert_eq!(drawn_slots(&steps, PICTURES), [0, 1]);
    assert_eq!(planned.warning(), None);
}

#[test]
fn pictures_draw_in_pass_b_with_depth() {
    let frame = Frame::split(pictures_over_a_card(&[2]), FrameOrdering::Depth);
    let (steps, _) = frame.steps_holding(&[2]);
    let pass_b = bind(PipelineRef::PassB(Kind::Picture), PICTURES);
    let at = steps.iter().position(|step| *step == pass_b);
    let tail = at.map_or(&[][..], |at| &steps[at..]);
    assert_eq!(
        tail,
        [pass_b, Step::Texture(TextureSlot::new(2)), draw(0..1)],
        "{steps:?}"
    );
}

#[test]
fn planning_pictures_allocates_nothing() {
    let frame = Frame::plain(pictures_over_a_card(&[1, 1, 2, 3, 1]));
    let batches = frame.scene.batches();
    let mut held = SlotSet::new();
    held.insert(TextureSlot::new(1));
    held.insert(TextureSlot::new(2));
    let plan = DrawPlan {
        layout: frame.layout(),
        set: CLAMPED,
        atlases: BOTH,
        glass: GlassForm::Fallback,
        counts: frame.packed.arrays.map(|(_, count)| count),
        runs: &frame.runs,
        routes: &frame.routes,
        textures: PictureTextures {
            pictures: &frame.scene.pictures,
            held,
        },
    };
    let textures = Cell::new(0);
    let mut planned = PlannedFrame::default();
    let ops = crate::alloc_count::heap_ops(|| {
        planned = plan_draws(&plan, &batches, &mut |step| {
            if matches!(step, Step::Texture(_)) {
                textures.set(textures.get() + 1);
            }
        });
    });
    assert_eq!(ops, 0);
    assert_eq!(textures.get(), 3, "slots 1, 2 and 1 again");
    assert_eq!(planned.warning(), Some(WARN_PICTURE_MISSING));
}

#[test]
fn a_slot_past_the_bound_still_warns() {
    use crate::backend::MAX_PICTURE_TEXTURES;
    // The scene drops a picture of such a slot, so the plan is given one directly: the set has no
    // place for the slot, and the frame warns all the same.
    let frame = Frame::plain(pictures_over_a_card(&[1, 1]));
    let pictures: Vec<Clipped<Picture>> = frame
        .scene
        .pictures
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let p = &c.item;
            let slot = if i == 1 {
                TextureSlot::new(MAX_PICTURE_TEXTURES)
            } else {
                p.texture
            };
            let item = Picture {
                bounds: p.bounds,
                uv: p.uv,
                radii: p.radii,
                opacity: p.opacity,
                texture: slot,
                generation: p.generation,
                opaque: p.opaque,
                secret: p.secret,
            };
            Clipped {
                item,
                clip: c.clip,
                darken: c.darken,
            }
        })
        .collect();
    let mut held = SlotSet::new();
    held.insert(TextureSlot::new(1));
    let plan = DrawPlan {
        layout: frame.layout(),
        set: CLAMPED,
        atlases: BOTH,
        glass: GlassForm::Fallback,
        counts: frame.packed.arrays.map(|(_, count)| count),
        runs: &frame.runs,
        routes: &frame.routes,
        textures: PictureTextures {
            pictures: &pictures,
            held,
        },
    };
    let mut steps = Vec::new();
    let planned = plan_draws(&plan, &frame.scene.batches(), &mut |step| steps.push(step));
    assert_eq!(drawn_slots(&steps, PICTURES), [0], "{steps:?}");
    assert!(planned.missing_pictures.is_empty(), "no place in the set");
    assert_eq!(planned.warning(), Some(WARN_PICTURE_MISSING));
}

#[test]
fn the_cost_model_draws_what_the_plan_draws_with_pictures() {
    use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
    let clamped = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::OpaquePath, StageChoice::Off);
    let depth = clamped.with_stage(RendererStage::OpaquePath, StageChoice::On);
    let runs = depth.with_lab_override(true).with_depth(false);
    let scene = || {
        let mut scene = pictures_over_a_card(&[1, 1, 2, 3, 1]);
        glyph(&mut scene, 0.0, 0.0);
        picture(&mut scene, 0.0, 0.0, 2);
        opaque(&mut scene, 4.0, 4.0, 30.0);
        scene
    };
    let frames = [
        (Frame::plain(scene()), &clamped),
        (Frame::split(scene(), FrameOrdering::Depth), &depth),
        (Frame::split(scene(), FrameOrdering::Runs), &runs),
    ];
    for (frame, config) in frames {
        let (steps, planned) = frame.steps_holding(&[1, 2, 3]);
        assert_eq!(planned.warning(), None);
        let drawn = steps
            .iter()
            .filter(|step| matches!(step, Step::Draw { .. }))
            .count();
        let modelled = frame.scene.cost_for(SURFACE, config).draws;
        assert_eq!(modelled, drawn, "{:?}", frame.layout());
    }
}
