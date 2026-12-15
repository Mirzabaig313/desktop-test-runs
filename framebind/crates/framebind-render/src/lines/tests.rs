use super::*;
use crate::alloc_count::heap_ops;
use crate::scene::{Batch, Kind, NO_CLIP, Scene, kind_index};
use crate::test_support::{line, mixed_batch, rect};

const SURFACE: Size = Size { w: 64, h: 64 };

/// A surface wider than it is high, for the tests that must tell the axes apart.
const SHORT: Size = Size { w: 64, h: 48 };

#[test]
fn a_line_inside_its_clip_needs_no_test() {
    // Half-width 1 and a feather pad of 1: the quad is x 8 to 32, y 18 to 22.
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    assert!(line_inside_clip(&l, rect(0.0, 0.0, 40.0, 40.0), SURFACE));
    // Fractional clip edges snap first: this clip keeps columns 8 to 31 and rows 18 to 21.
    assert!(line_inside_clip(&l, rect(7.6, 17.6, 24.8, 4.8), SURFACE));
    // The quad's own rectangle: its edges are the snapped edges.
    assert!(line_inside_clip(&l, rect(8.0, 18.0, 24.0, 4.0), SURFACE));
}

#[test]
fn a_line_touching_the_edge_keeps_it() {
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    // The stroke itself (y 19 to 21) fills this clip; its feathered quad (y 18 to 22) crosses.
    assert!(!line_inside_clip(&l, rect(0.0, 19.0, 40.0, 2.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 18.0, 40.0, 3.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(9.0, 0.0, 40.0, 40.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, 31.0, 40.0), SURFACE));
}

#[test]
fn a_diagonal_line_uses_its_rotated_rectangle() {
    // At 45 degrees the quad reaches 4 * 0.7071 = 2.83 px past each end on both axes, not the
    // 2 px that the segment's box grown by the pad holds.
    let l = line([20.0, 20.0], [30.0, 30.0], 2.0);
    assert!(!line_inside_clip(&l, rect(18.0, 18.0, 14.0, 14.0), SURFACE));
    assert!(line_inside_clip(&l, rect(17.0, 17.0, 16.0, 16.0), SURFACE));
}

#[test]
fn an_empty_clip_keeps_the_test() {
    let l = line([10.0, 20.0], [30.0, 20.0], 2.0);
    // No pixel centre lies in 2.6 to 2.9.
    assert!(!line_inside_clip(&l, rect(2.6, 0.0, 0.3, 64.0), SURFACE));
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, -5.0, 40.0), SURFACE));
}

#[test]
fn a_full_width_divider_needs_no_test() {
    // Its quad (x -12 to 76) reaches past both edges of the 64 px surface; nothing past the
    // edge is written, so a clip that holds every column leaves both sides open.
    let l = line([-10.0, 20.0], [74.0, 20.0], 2.0);
    assert!(line_inside_clip(&l, rect(0.0, 0.0, 64.0, 40.0), SURFACE));
    assert!(line_inside_clip(&l, rect(-50.0, 0.0, 200.0, 40.0), SURFACE));
    assert!(line_inside_clip(&l, NO_CLIP, SURFACE));
    // A closed y still cuts it: the quad (y 18 to 22) crosses a clip that ends at row 20.
    assert!(!line_inside_clip(&l, rect(0.0, 0.0, 64.0, 20.0), SURFACE));
}

/// Fails unless `clip` snaps to `columns` and `rows` (the first and last-plus-one column and
/// row) on `SURFACE`, so a test names the values it means.
fn assert_snaps_to(clip: Rect, columns: Range<u32>, rows: Range<u32>) {
    let s = snap_clip(clip.to_array(), SURFACE);
    assert_eq!((s.columns(), s.rows()), (columns, rows), "{clip:?}");
}

#[test]
fn an_edge_clip_lets_a_line_overhang() {
    // Right: a clip ending at 63.4 keeps column 62 and stops short of the last (closed at 63); one
    // ending at 63.6 keeps the last column (open at 64).
    let right = line([40.0, 20.0], [74.0, 20.0], 2.0);
    let (closed, open) = (rect(0.0, 0.0, 63.4, 40.0), rect(0.0, 0.0, 63.6, 40.0));
    assert_snaps_to(closed, 0..63, 0..40);
    assert_snaps_to(open, 0..64, 0..40);
    assert!(!line_inside_clip(&right, closed, SURFACE));
    assert!(line_inside_clip(&right, open, SURFACE));
    // Left, mirrored: a clip starting at 0.6 starts at column 1 (closed), one at 0.4 at column 0.
    let left = line([-10.0, 20.0], [30.0, 20.0], 2.0);
    let (closed, open) = (rect(0.6, 0.0, 60.0, 40.0), rect(0.4, 0.0, 60.0, 40.0));
    assert_snaps_to(closed, 1..61, 0..40);
    assert_snaps_to(open, 0..60, 0..40);
    assert!(!line_inside_clip(&left, closed, SURFACE));
    assert!(line_inside_clip(&left, open, SURFACE));
    // The same on y, on a surface 48 px high and 64 wide so that a height read as a width shows,
    // with a vertical line past the bottom and the top.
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
    // Under a clip that holds the whole surface both sides are open, and only the range
    // comparison on a NaN corner keeps the test.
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
    // The overhang is bounded: just inside it the line is inside, just past it the test stays.
    let reach = MAX_LINE_OVERHANG_PX as f32;
    let near = line([-reach + 4.0, 20.0], [30.0, 20.0], 2.0);
    assert!(line_inside_clip(&near, NO_CLIP, SURFACE));
    let far = line([-reach - 4.0, 20.0], [30.0, 20.0], 2.0);
    assert!(!line_inside_clip(&far, NO_CLIP, SURFACE));
    let past = line([30.0, 20.0], [64.0 + reach + 4.0, 20.0], 2.0);
    assert!(!line_inside_clip(&past, NO_CLIP, SURFACE));
    let within = line([30.0, 20.0], [64.0 + reach - 4.0, 20.0], 2.0);
    assert!(line_inside_clip(&within, NO_CLIP, SURFACE));
    // The same on y, on the surface 48 px high: the bound there is 48 plus the overhang.
    let below = line([20.0, 30.0], [20.0, 48.0 + reach + 4.0], 2.0);
    assert!(!line_inside_clip(&below, NO_CLIP, SHORT));
    let within = line([20.0, 30.0], [20.0, 48.0 + reach - 4.0], 2.0);
    assert!(line_inside_clip(&within, NO_CLIP, SHORT));
    let above = line([20.0, -reach - 4.0], [20.0, 30.0], 2.0);
    assert!(!line_inside_clip(&above, NO_CLIP, SHORT));
}

const TESTED: LineRoute = LineRoute::WithClipTest;
const UNTESTED: LineRoute = LineRoute::WithoutClipTest;

/// A `kept` count that keeps every line.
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
    // Runs follow the lines' order and cover the range exactly: no run is moved before another.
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
    // A part of the batch splits where the batch does.
    let part: Vec<_> = routes.runs(1..4).collect();
    assert_eq!(part, [(TESTED, 1..2), (UNTESTED, 2..4)]);
    assert_eq!(routes.runs(3..3).count(), 0);
    // Each line's route is what `line_inside_clip` says of it.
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
    // Four runs are four draws where one batch was one: three added.
    assert_eq!(extra_line_draws(&mixed_batch(), SURFACE, ALL), 3);
    assert_eq!(extra_line_draws(&Scene::default(), SURFACE, ALL), 0);
}

#[test]
fn ring_dropped_lines_are_not_routed() {
    // The ring kept the first three of five lines: inside, crossing, inside. The fourth is
    // inside too, but it was dropped, so it has no route and keeps the test, and the words
    // describe three lines.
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
    // The draw count follows: runs of the kept lines only (inside, crossing, inside is two
    // added), where all five lines give three.
    assert_eq!(extra_line_draws(&s, SURFACE, 3), 2);
    assert_eq!(extra_line_draws(&s, SURFACE, 1), 0);
    assert_eq!(extra_line_draws(&s, SURFACE, 0), 0);
}

#[test]
fn an_unfilled_router_keeps_the_test() {
    // Lines past what was filled, and a router never filled, draw with the clip test: the
    // pipeline that is right for any line.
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
    // The first fill grows the router; later ones, for a scene of the same size, reuse it.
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
