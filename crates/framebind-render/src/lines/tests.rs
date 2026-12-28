use super::*;
use crate::alloc_count::heap_ops;
use crate::scene::{Batch, Kind, NO_CLIP, Scene, kind_index};
use crate::test_support::{line, mixed_batch, rect};

const SURFACE: Size = Size { w: 64, h: 64 };

/// Not square, so that mixed-up axes show.
const SHORT: Size = Size { w: 64, h: 48 };

#[test]
fn a_line_inside_its_clip_needs_no_test() {
    // The quad covers x 8 to 32 and y 18 to 22.
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    assert!(line_inside_clip(&l, rect(0.0, 0.0, 40.0, 40.0), SURFACE));
    // Snaps to columns 8 to 31 and rows 18 to 21.
    assert!(line_inside_clip(&l, rect(7.6, 17.6, 24.8, 4.8), SURFACE));
    assert!(line_inside_clip(&l, rect(8.0, 18.0, 24.0, 4.0), SURFACE));
}

#[test]
fn a_line_touching_the_edge_keeps_it() {
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    // The stroke fits this clip but its feather does not.
    assert!(!line_inside_clip(&l, rect(0.0, 19.0, 40.0, 2.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 18.0, 40.0, 3.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(9.0, 0.0, 40.0, 40.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, 31.0, 40.0), SURFACE));
}

#[test]
fn a_diagonal_line_uses_its_rotated_rectangle() {
    // At 45 degrees the quad reaches 2.83 px past each end on both axes.
    let l = line([20.0, 20.0], [30.0, 30.0], 2.0);
    assert!(!line_inside_clip(&l, rect(18.0, 18.0, 14.0, 14.0), SURFACE));
    assert!(line_inside_clip(&l, rect(17.0, 17.0, 16.0, 16.0), SURFACE));
}

#[test]
fn an_empty_clip_keeps_the_test() {
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    // No pixel centre lies between 2.6 and 2.9.
    assert!(!line_inside_clip(&l, rect(2.6, 0.0, 0.3, 64.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, -5.0, 40.0), SURFACE));
}

#[test]
fn a_full_width_divider_needs_no_test() {
    // Reaches past both sides of the surface, where nothing is drawn.
    let l = line([-10.0, 20.0], [74.0, 20.0], 2.0);
    assert!(line_inside_clip(&l, rect(0.0, 0.0, 64.0, 40.0), SURFACE));
    assert!(line_inside_clip(&l, rect(-50.0, 0.0, 200.0, 40.0), SURFACE));
    assert!(line_inside_clip(&l, NO_CLIP, SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, 64.0, 20.0), SURFACE));
}

fn assert_snaps_to(clip: Rect, columns: Range<u32>, rows: Range<u32>) {
    let s = snap_clip(clip.to_array(), SURFACE);
    assert_eq!((s.columns(), s.rows()), (columns, rows), "{clip:?}");
}

#[test]
fn an_edge_clip_lets_a_line_overhang() {
    // 63.4 snaps to column 63, which is inside the surface, and 63.6 to its edge.
    let right = line([40.0, 20.0], [74.0, 20.0], 2.0);
    let (closed, open) = (rect(0.0, 0.0, 63.4, 40.0), rect(0.0, 0.0, 63.6, 40.0));
    assert_snaps_to(closed, 0..63, 0..40);
    assert_snaps_to(open, 0..64, 0..40);
    assert!(!line_inside_clip(&right, closed, SURFACE));
    assert!(line_inside_clip(&right, open, SURFACE));
    let left = line([-10.0, 20.0], [30.0, 20.0], 2.0);
    let (closed, open) = (rect(0.6, 0.0, 60.0, 40.0), rect(0.4, 0.0, 60.0, 40.0));
    assert_snaps_to(closed, 1..61, 0..40);
    assert_snaps_to(open, 0..60, 0..40);
    assert!(!line_inside_clip(&left, closed, SURFACE));
    assert!(line_inside_clip(&left, open, SURFACE));
    // The same on y.
    let down = line([20.0, 30.0], [20.0, 60.0], 2.0);
    let (closed, open) = (rect(0.0, 0.0, 40.0, 47.4), rect(0.0, 0.0, 40.0, 47.6));
    assert!(!line_inside_clip(&down, closed, SHORT));
    assert!(line_inside_clip(&down, open, SHORT));
    let up = line([20.0, -10.0], [20.0, 30.0], 2.0);
    let (closed, open) = (rect(0.0, 0.6, 40.0, 40.0), rect(0.0, 0.4, 40.0, 40.0));
    assert!(!line_inside_clip(&up, closed, SHORT));
    assert!(line_inside_clip(&up, open, SHORT));
}

#[test]
fn a_nan_line_keeps_the_test() {
    // Under these clips every side is open, so only NaN can fail.
    for clip in [NO_CLIP, rect(0.0, 0.0, 64.0, 64.0)] {
        let l = line([f32::NAN, 20.0], [30.0, 20.0], 2.0);
        assert!(!line_inside_clip(&l, clip, SURFACE));
        let l = line([10.0, f32::NAN], [30.0, 20.0], 2.0);
        assert!(!line_inside_clip(&l, clip, SURFACE));
        let l = line([10.0, 20.0], [f32::INFINITY, 20.0], 2.0);
        assert!(!line_inside_clip(&l, clip, SURFACE));
    }
}

#[test]
fn a_distant_line_keeps_the_test() {
    let reach = MAX_LINE_OVERHANG_PX as f32;
    let near = line([-reach + 4.0, 20.0], [30.0, 20.0], 2.0);
    assert!(line_inside_clip(&near, NO_CLIP, SURFACE));
    let far = line([-reach - 4.0, 20.0], [30.0, 20.0], 2.0);
    assert!(!line_inside_clip(&far, NO_CLIP, SURFACE));
    let past = line([30.0, 20.0], [64.0 + reach + 4.0, 20.0], 2.0);
    assert!(!line_inside_clip(&past, NO_CLIP, SURFACE));
    let within = line([30.0, 20.0], [64.0 + reach - 4.0, 20.0], 2.0);
    assert!(line_inside_clip(&within, NO_CLIP, SURFACE));
    let below = line([20.0, 30.0], [20.0, 48.0 + reach + 4.0], 2.0);
    assert!(!line_inside_clip(&below, NO_CLIP, SHORT));
    let within = line([20.0, 30.0], [20.0, 48.0 + reach - 4.0], 2.0);
    assert!(line_inside_clip(&within, NO_CLIP, SHORT));
    let above = line([20.0, -reach - 4.0], [20.0, 30.0], 2.0);
    assert!(!line_inside_clip(&above, NO_CLIP, SHORT));
}

const TESTED: LineRoute = LineRoute::WithClipTest;
const UNTESTED: LineRoute = LineRoute::WithoutClipTest;

const ALL: u32 = u32::MAX;

#[test]
fn routing_keeps_paint_order_in_a_batch() {
    let s = mixed_batch();
    assert_eq!(
        s.batches(),
        [Batch {
            kind: Kind::Line,
            range: 0..5
        }]
    );
    let mut routes = LineRoutes::new();
    routes.fill(&s, SURFACE, ALL);
    let runs: Vec<_> = routes.runs(0..5).collect();
    assert_eq!(
        runs,
        [
            (UNTESTED, 0..1),
            (TESTED, 1..2),
            (UNTESTED, 2..4),
            (TESTED, 4..5)
        ]
    );
    let part: Vec<_> = routes.runs(1..4).collect();
    assert_eq!(part, [(TESTED, 1..2), (UNTESTED, 2..4)]);
    assert_eq!(routes.runs(3..3).count(), 0);
    for (i, c) in s.lines.iter().enumerate() {
        let inside = line_inside_clip(&c.item, c.clip, SURFACE);
        let want = if inside { UNTESTED } else { TESTED };
        let i = i as u32;
        assert_eq!(routes.runs(i..i + 1).next(), Some((want, i..i + 1)));
    }
}

#[test]
fn one_way_routing_is_one_run() {
    let mut s = Scene::default();
    s.push_clip(rect(10.0, 10.0, 40.0, 40.0));
    for y in [20.0, 25.0, 30.0] {
        s.push_line(line([20.0, y], [30.0, y], 2.0));
    }
    let mut routes = LineRoutes::new();
    routes.fill(&s, SURFACE, ALL);
    assert_eq!(routes.runs(0..3).collect::<Vec<_>>(), [(UNTESTED, 0..3)]);
    assert_eq!(extra_line_draws(&s, SURFACE, ALL), 0);
    let mut crossing = Scene::default();
    crossing.push_clip(rect(10.0, 10.0, 40.0, 40.0));
    for y in [20.0, 25.0] {
        crossing.push_line(line([0.0, y], [60.0, y], 2.0));
    }
    routes.fill(&crossing, SURFACE, ALL);
    assert_eq!(routes.runs(0..2).collect::<Vec<_>>(), [(TESTED, 0..2)]);
    assert_eq!(extra_line_draws(&crossing, SURFACE, ALL), 0);
}

#[test]
fn a_mixed_batch_adds_a_draw_per_run() {
    assert_eq!(extra_line_draws(&mixed_batch(), SURFACE, ALL), 3);
    assert_eq!(extra_line_draws(&Scene::default(), SURFACE, ALL), 0);
}

#[test]
fn ring_dropped_lines_are_not_routed() {
    // The fourth line is inside its clip too, but the ring did not keep it.
    let s = mixed_batch();
    let mut routes = LineRoutes::new();
    routes.fill(&s, SURFACE, 3);
    assert_eq!(
        routes.runs(0..5).collect::<Vec<_>>(),
        [
            (UNTESTED, 0..1),
            (TESTED, 1..2),
            (UNTESTED, 2..3),
            (TESTED, 3..5)
        ]
    );
    assert_eq!(routes.bits.len(), 1);
    routes.fill(&s, SURFACE, 0);
    assert_eq!(routes.runs(0..5).collect::<Vec<_>>(), [(TESTED, 0..5)]);
    assert_eq!(extra_line_draws(&s, SURFACE, 3), 2);
    assert_eq!(extra_line_draws(&s, SURFACE, 1), 0);
    assert_eq!(extra_line_draws(&s, SURFACE, 0), 0);
}

#[test]
fn an_unfilled_router_keeps_the_test() {
    let mut routes = LineRoutes::new();
    assert_eq!(routes.runs(0..3).collect::<Vec<_>>(), [(TESTED, 0..3)]);
    routes.fill(&mixed_batch(), SURFACE, ALL);
    let beyond: Vec<_> = routes.runs(3..8).collect();
    assert_eq!(beyond, [(UNTESTED, 3..4), (TESTED, 4..8)]);
    routes.fill(&Scene::default(), SURFACE, ALL);
    assert_eq!(routes.runs(0..2).collect::<Vec<_>>(), [(TESTED, 0..2)]);
}

#[test]
fn routing_allocates_nothing() {
    let mut s = Scene::default();
    s.push_clip(rect(10.0, 10.0, 40.0, 40.0));
    for i in 0..300 {
        let y = 12.0 + (i % 30) as f32;
        if i % 3 == 0 {
            s.push_line(line([0.0, y], [60.0, y], 2.0));
        } else {
            s.push_line(line([20.0, y], [30.0, y], 2.0));
        }
    }
    assert_eq!(s.instance_counts()[kind_index(Kind::Line)], 300);
    let mut routes = LineRoutes::new();
    routes.fill(&s, SURFACE, ALL);
    let mut runs = 0;
    let mut extra = 0;
    let ops = heap_ops(|| {
        routes.fill(&s, SURFACE, ALL);
        runs = routes.runs(0..300).count();
        extra = extra_line_draws(&s, SURFACE, ALL);
    });
    assert_eq!(ops, 0);
    assert_eq!(
        runs, 200,
        "every third line crosses: 100 crossing runs, 100 inside"
    );
    assert_eq!(extra, 199);
}
