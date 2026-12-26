use super::*;
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::lines::LineRoute;
use crate::pipelines::RenderPassUse;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{ColorGlyph, Glyph, Kind, Quad, Shadow};
use crate::test_support::{line, rect};

const EXACT: OcclusionPlan = OcclusionPlan::exact();
const IMPRECISE: OcclusionPlan = OcclusionPlan::zero_or_non_zero();

/// A query set with no pool: the pure parts never touch it.
fn queries(plan: OcclusionPlan) -> OcclusionQueries {
    OcclusionQueries::with_pool(vk::QueryPool::null(), plan)
}

/// Plans a sampled frame for slot `slot` at `now_ns`, with `drawn_px` of pass B, and marks it
/// submitted as `Draw::submit` does after `queue_submit` succeeds.
fn sample(q: &mut OcclusionQueries, slot: usize, now_ns: i64, drawn_px: f64) -> PassBQuery {
    let planned = q
        .plan_frame(now_ns, true, || drawn_px)
        .expect("the sample is due");
    q.mark_submitted(slot);
    planned
}

/// A square-cornered quad with no border.
fn quad_of(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// A scene of one opaque quad, `side` px wide and high, at whole pixels.
fn opaque_quad(side: f32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(quad_of(
        rect(10.0, 10.0, side, side),
        Rgba(200, 100, 50, 255),
    ));
    scene
}

#[test]
fn hidden_is_drawn_minus_passed() {
    let exact = |drawn, passed| hidden_pixels_of(drawn, passed, Precision::Exact);
    assert_eq!(exact(1_000.0, 400), Some(600));
    assert_eq!(exact(1_000.0, 0), Some(1_000));
    assert_eq!(exact(1_000.0, 1_000), Some(0));
    // The area is an estimate: a count past it is not a negative number.
    assert_eq!(exact(1_000.0, 1_001), Some(0));
    // The area rounds to the nearest sample.
    assert_eq!(exact(1_000.4, 0), Some(1_000));
    assert_eq!(exact(1_000.6, 0), Some(1_001));
    // An area that is not a number draws nothing.
    for bad in [f64::NAN, f64::NEG_INFINITY, -5.0] {
        assert_eq!(exact(bad, 3), Some(0), "{bad}");
    }
    // Through the query set: the sampled frame's area and the read count.
    let mut q = queries(EXACT);
    sample(&mut q, 0, 0, 1_000.0);
    assert_eq!(q.collect(0, |_| Ok(400)), Some(600));
    assert_eq!(q.last_hidden(), Some(600));
}

#[test]
fn imprecise_queries_give_the_area_or_none() {
    // Any non-zero count only says that something passed: it is not a count, so no number is
    // known, and it is not read as 0 hidden pixels.
    for passed in [1, 2, 77, u64::MAX] {
        assert_eq!(
            hidden_pixels_of(1_000.0, passed, Precision::ZeroOrNonZero),
            None,
            "{passed}"
        );
    }
    // Nothing passed: pass B was hidden whole, which a boolean does tell.
    assert_eq!(
        hidden_pixels_of(1_000.0, 0, Precision::ZeroOrNonZero),
        Some(1_000)
    );
    assert_eq!(hidden_pixels_of(0.0, 0, Precision::ZeroOrNonZero), Some(0));
    let mut q = queries(IMPRECISE);
    sample(&mut q, 0, 0, 5_000.0);
    assert_eq!(q.collect(0, |_| Ok(0)), Some(5_000));
    // A later sample that only says "something passed" leaves no number, not the old one.
    sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS, 5_000.0);
    assert_eq!(q.collect(1, |_| Ok(123_456)), None);
    assert_eq!(q.last_hidden(), None);
}

#[test]
fn a_query_not_ready_gives_none() {
    for error in [vk::Result::NOT_READY, vk::Result::ERROR_DEVICE_LOST] {
        let mut q = queries(EXACT);
        sample(&mut q, 0, 0, 900.0);
        assert_eq!(q.collect(0, |_| Ok(100)), Some(800));
        sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS, 900.0);
        assert_eq!(q.collect(1, |_| Err(error)), None, "{error:?}");
        assert_eq!(
            q.last_hidden(),
            Some(800),
            "never replaced by 0 or by drawn: {error:?}"
        );
    }
}

#[test]
fn a_second_without_a_depth_frame_drops_it() {
    let mut q = queries(EXACT);
    sample(&mut q, 0, 0, 900.0);
    assert_eq!(q.collect(0, |_| Ok(100)), Some(800));
    // The second is not over: the number stays, whatever the frame is.
    q.plan_frame(OCCLUSION_SAMPLE_INTERVAL_NS - 1, false, || 0.0);
    assert_eq!(q.last_hidden(), Some(800));
    // The second is over and the frame is not a depth frame of the app: no number is current.
    let planned = q.plan_frame(OCCLUSION_SAMPLE_INTERVAL_NS, false, || 0.0);
    assert!(planned.is_none());
    assert_eq!(q.last_hidden(), None);
    // The next depth frame is sampled, and its result is a number again.
    sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS + 500, 900.0);
    assert_eq!(q.collect(1, |_| Ok(300)), Some(600));
    assert_eq!(q.last_hidden(), Some(600));
}

#[test]
fn a_number_that_is_never_replaced_goes_stale() {
    let mut q = queries(EXACT);
    sample(&mut q, 0, 0, 900.0);
    assert_eq!(q.collect(0, |_| Ok(100)), Some(800));
    // Every later sample is unread, so the number stays only while it is young.
    sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS, 900.0);
    assert_eq!(q.collect(1, |_| Err(vk::Result::NOT_READY)), None);
    assert_eq!(q.last_hidden(), Some(800));
    sample(&mut q, 0, 2 * OCCLUSION_SAMPLE_INTERVAL_NS, 900.0);
    assert_eq!(q.last_hidden(), None, "two intervals old");
    assert_eq!(q.collect(0, |_| Ok(0)), Some(900));
}

#[test]
fn a_slot_never_submitted_is_not_read() {
    let mut q = queries(EXACT);
    // Planned, but the submit failed: the slot is never marked.
    q.plan_frame(0, true, || 10.0).expect("due");
    assert_eq!(
        q.collect(0, |_| panic!("an unsubmitted slot is not read")),
        None
    );
    // A read slot is used up.
    sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS, 10.0);
    assert_eq!(q.collect(1, |_| Ok(4)), Some(6));
    assert_eq!(
        q.collect(1, |_| panic!("a read slot is not read twice")),
        None
    );
}

#[test]
fn no_query_pool_when_the_report_is_off() {
    assert!(OcclusionPlan::for_device(false, true, true).is_none());
    assert!(OcclusionPlan::for_device(false, true, false).is_none());
    // No depth frame is ever drawn without depth, so no pass B has a query.
    assert!(OcclusionPlan::for_device(true, false, true).is_none());
    assert_eq!(OcclusionPlan::for_device(true, true, true), Some(EXACT));
    assert_eq!(
        OcclusionPlan::for_device(true, true, false),
        Some(IMPRECISE)
    );
}

#[test]
fn the_precise_bit_follows_the_feature() {
    assert_eq!(EXACT.control_flags(), vk::QueryControlFlags::PRECISE);
    assert_eq!(IMPRECISE.control_flags(), vk::QueryControlFlags::empty());
    assert_eq!(EXACT.precision(), Precision::Exact);
    assert_eq!(IMPRECISE.precision(), Precision::ZeroOrNonZero);
}

#[test]
fn a_sample_is_taken_once_a_second() {
    let mut s = Sampler::default();
    assert!(s.due(0, true), "the first depth frame is sampled");
    assert!(!s.due(1, true));
    assert!(!s.due(OCCLUSION_SAMPLE_INTERVAL_NS - 1, true));
    assert!(s.due(OCCLUSION_SAMPLE_INTERVAL_NS, true));
    assert!(!s.due(OCCLUSION_SAMPLE_INTERVAL_NS + 5, true));
    assert!(s.due(2 * OCCLUSION_SAMPLE_INTERVAL_NS, true));
    // 60 frames a second sample one of them.
    let mut s = Sampler::default();
    let frame_ns = 1_000_000_000 / 60;
    let taken = (0..600).filter(|i| s.due(i * frame_ns, true)).count();
    assert_eq!(taken, 10, "ten seconds of frames, ten samples");
}

#[test]
fn only_depth_frames_are_sampled() {
    assert!(eligible_for_sample(FrameLayout::Depth, true));
    assert!(!eligible_for_sample(FrameLayout::Plain, true));
    assert!(!eligible_for_sample(FrameLayout::Runs, true));
    // The retention check's marker and held frames are not the app's.
    assert!(!eligible_for_sample(FrameLayout::Depth, false));
    // A frame that is not eligible does not use up the second.
    let mut s = Sampler::default();
    assert!(!s.due(0, false));
    assert!(s.due(1, true));
    assert!(!s.due(2, false));
    assert!(!s.due(3, true));
}

#[test]
fn the_area_is_priced_only_when_due() {
    let mut q = queries(EXACT);
    assert!(q.plan_frame(0, false, || panic!("not eligible")).is_none());
    q.plan_frame(0, true, || 1.0).expect("due");
    assert!(
        q.plan_frame(1, true, || panic!("not due")).is_none(),
        "the second is not over"
    );
}

#[test]
fn each_sample_takes_the_next_query() {
    let mut q = queries(EXACT);
    let mut seen = Vec::new();
    for i in 0..2 * MAX_OCCLUSION_QUERIES {
        let planned = sample(
            &mut q,
            i as usize % FRAMES_IN_FLIGHT as usize,
            i64::from(i) * OCCLUSION_SAMPLE_INTERVAL_NS,
            1.0,
        );
        assert_eq!(planned.index, i % MAX_OCCLUSION_QUERIES);
        seen.push(planned.index);
        q.collect(i as usize % FRAMES_IN_FLIGHT as usize, |_| Ok(0));
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), MAX_OCCLUSION_QUERIES as usize);
    // The pool is the approved size. That it exceeds the frames in flight is a compile-time
    // assertion beside the constant.
    assert_eq!(MAX_OCCLUSION_QUERIES, 4);
}

#[test]
fn a_query_in_flight_is_never_reset_again() {
    // Two slots are submitted and unread when the next sample is planned: the next query is
    // neither of theirs.
    let mut q = queries(EXACT);
    let a = sample(&mut q, 0, 0, 1.0);
    let b = sample(&mut q, 1, OCCLUSION_SAMPLE_INTERVAL_NS, 1.0);
    let c = q
        .plan_frame(2 * OCCLUSION_SAMPLE_INTERVAL_NS, true, || 1.0)
        .expect("due");
    assert!(c.index != a.index && c.index != b.index);
}

#[test]
fn a_failed_pool_means_no_queries() {
    let failed = Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
    assert!(OcclusionQueries::from_pool(failed, EXACT).is_none());
    let made = OcclusionQueries::from_pool(Ok(vk::QueryPool::null()), EXACT).expect("made");
    assert_eq!(made.last_hidden(), None);
}

#[test]
fn the_area_leaves_out_the_interiors() {
    let scene = opaque_quad(100.0);
    let surface = Size { w: 400, h: 400 };
    let drawn = pass_b_drawn_px(&scene, surface);
    // The whole quad, priced as a plain frame, less what pass A draws: the strips only.
    let whole = scene.cost(surface);
    assert_eq!(whole.blended_plain.area_px, 10_000.0);
    assert!(drawn > 0.0 && drawn < 1_000.0, "{drawn}");
    let cut = scene.cost_for(surface, &opaque_config());
    assert_eq!(drawn + cut.opaque_flat.area_px, 10_000.0);
}

#[test]
fn the_area_is_priced_without_hiding_anything() {
    // Two quads, the later one covering the earlier one's interior. The depth test hides the
    // earlier one's strips; the area drawn is what pass B rasterises before that test.
    let mut scene = opaque_quad(100.0);
    scene.push_quad(Quad {
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 200.0,
        },
        radii: [0.0; 4],
        fill: Rgba(1, 2, 3, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let surface = Size { w: 400, h: 400 };
    let drawn = pass_b_drawn_px(&scene, surface);
    let priced_with_depth = scene.cost_for(surface, &opaque_config());
    assert!(priced_with_depth.hidden.area_px > 0.0);
    let shaded = priced_with_depth.blended_plain.area_px + priced_with_depth.rounded.area_px;
    assert!(
        (drawn - (shaded + priced_with_depth.hidden.area_px)).abs() < 1e-6,
        "{drawn} against {shaded} + {}",
        priced_with_depth.hidden.area_px
    );
}

#[test]
fn pass_b_area_allocates_nothing() {
    let mut scene = opaque_quad(100.0);
    scene.push_shadow(Shadow {
        bounds: rect(20.0, 20.0, 60.0, 40.0),
        radius: 4.0,
        blur: 3.0,
        color: Rgba(0, 0, 0, 90),
    });
    scene.push_quad(Quad {
        radii: [6.0; 4],
        ..quad_of(rect(50.0, 50.0, 80.0, 60.0), Rgba(1, 2, 3, 128))
    });
    scene.push_glyph(Glyph {
        bounds: rect(12.0, 120.0, 10.0, 14.0),
        uv: rect(0.0, 0.0, 10.0, 14.0),
        color: Rgba(255, 255, 255, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(30.0, 120.0, 14.0, 14.0),
        uv: rect(0.0, 0.0, 14.0, 14.0),
        opacity: 255,
    });
    scene.push_line(line([8.0, 150.0], [120.0, 160.0], 2.0));
    let surface = Size { w: 400, h: 400 };
    let mut drawn = 0.0;
    assert_eq!(heap_ops(|| drawn = pass_b_drawn_px(&scene, surface)), 0);
    // Every kind is in the walk, so a count of 0 is not an empty one.
    assert!(drawn > 1_000.0, "{drawn}");
}

#[test]
fn pass_b_starts_before_its_first_draw() {
    let steps = [
        bind(PipelineRef::Opaque(RenderPassUse::ColourDepth)),
        draw(),
        bind(PipelineRef::PassB(Kind::Quad)),
        draw(),
        bind(PipelineRef::PassB(Kind::Glyph)),
        draw(),
    ];
    let mut marks = PassBMarks::new(Some(7_u32));
    let begins: Vec<_> = steps.iter().map(|s| marks.before(s)).collect();
    assert_eq!(begins, [None, None, Some(7), None, None, None]);
    assert_eq!(marks.finish(), Closing::End(7), "ended after the last draw");
}

#[test]
fn pass_b_without_interiors_still_starts() {
    // With no interior there is no pass A draw: the first step is pass B's.
    let mut marks = PassBMarks::new(Some(3_u32));
    assert_eq!(
        marks.before(&bind(PipelineRef::PassB(Kind::Shadow))),
        Some(3)
    );
    assert_eq!(marks.before(&draw()), None);
    assert_eq!(marks.finish(), Closing::End(3));
}

#[test]
fn an_empty_pass_b_still_pairs() {
    // Only pass A drew: the query is begun and ended with nothing between, so its result is 0
    // and not an unavailable query.
    let mut marks = PassBMarks::new(Some(5_u32));
    assert_eq!(
        marks.before(&bind(PipelineRef::Opaque(RenderPassUse::ColourDepth))),
        None
    );
    assert_eq!(marks.before(&draw()), None);
    assert_eq!(marks.finish(), Closing::BeginAndEnd(5));
}

#[test]
fn a_draw_without_a_query_records_none() {
    // The lab's draws pass no query: nothing begins and nothing ends, whatever the steps.
    let mut marks = PassBMarks::<u32>::new(None);
    for step in [
        bind(PipelineRef::PassB(Kind::Quad)),
        draw(),
        bind(PipelineRef::Opaque(RenderPassUse::ColourDepth)),
    ] {
        assert_eq!(marks.before(&step), None);
    }
    assert_eq!(marks.finish(), Closing::Nothing);
}

#[test]
fn the_query_begins_once() {
    let mut marks = PassBMarks::new(Some(1_u32));
    let begins = [
        PipelineRef::PassB(Kind::Quad),
        PipelineRef::PassB(Kind::Glyph),
        PipelineRef::Line(LineRoute::WithoutClipTest, RenderPassUse::ColourDepth),
        PipelineRef::PassB(Kind::Quad),
    ]
    .map(|pipeline| marks.before(&bind(pipeline)));
    assert_eq!(begins, [Some(1), None, None, None]);
}

fn bind(pipeline: PipelineRef) -> Step {
    Step::Bind { pipeline, array: 0 }
}

fn draw() -> Step {
    Step::Draw { first: 0, count: 1 }
}

/// The config the backend prices the frame with in depth mode: the opaque path with its two
/// stages on.
fn opaque_config() -> RendererConfig {
    RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::OpaquePath, StageChoice::On)
}
