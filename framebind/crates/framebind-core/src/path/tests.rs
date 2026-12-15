//! [`Path`]: the verbs and points it keeps, its bounds and what it refuses.

use super::*;

/// A path of a move and `lines` lines along the x axis.
fn lines(lines: usize) -> Path {
    let mut path = Path::new();
    path.move_to((0.0, 0.0));
    for i in 0..lines {
        path.line_to((i as f32, 1.0));
    }
    path
}

#[test]
fn a_path_keeps_its_verbs_in_order() {
    let mut path = Path::new();
    path.move_to((1.0, 2.0))
        .line_to((3.0, 4.0))
        .quad_to((5.0, 6.0), (7.0, 8.0))
        .cubic_to((9.0, 10.0), (11.0, 12.0), (13.0, 14.0))
        .close()
        .move_to((15.0, 16.0));
    assert_eq!(
        path.verbs,
        [
            Verb::Move,
            Verb::Line,
            Verb::Quad,
            Verb::Cubic,
            Verb::Close,
            Verb::Move
        ]
    );
    let expected: Vec<(f32, f32)> = (0..8)
        .map(|i| (2.0 * i as f32 + 1.0, 2.0 * i as f32 + 2.0))
        .collect();
    assert_eq!(path.points, expected, "end and control points, in order");
    assert!(!path.is_cut());
}

#[test]
fn an_add_past_the_verb_bound_is_refused() {
    let mut path = lines(MAX_PATH_VERBS - 1);
    assert_eq!(path.verbs.len(), MAX_PATH_VERBS);
    assert!(!path.is_cut(), "the bound itself is allowed");
    let kept = path.clone();
    path.line_to((5.0, 5.0));
    assert!(path.is_cut());
    assert_eq!(path.verbs, kept.verbs, "the path keeps what it had");
    assert_eq!(path.points, kept.points);
    // A cut path refuses every later add, even one that would fit.
    path.close();
    assert_eq!(path.verbs.len(), MAX_PATH_VERBS);
}

#[test]
fn an_add_past_the_point_bound_is_refused() {
    // With the crate's bounds the verb bound comes first (a verb adds at most three points,
    // checked when the crate compiles), so the point bound is reached through a path with
    // smaller bounds.
    let mut path = Path::with_limits(16, 5);
    path.move_to((0.0, 0.0))
        .cubic_to((1.0, 1.0), (2.0, 2.0), (3.0, 3.0));
    assert_eq!(path.points.len(), 4);
    path.quad_to((4.0, 4.0), (5.0, 5.0));
    assert!(path.is_cut(), "two more points do not fit");
    assert_eq!(
        path.verbs,
        [Verb::Move, Verb::Cubic],
        "the path keeps what it had"
    );
    assert_eq!(path.points.len(), 4);
    path.line_to((6.0, 6.0));
    assert_eq!(
        path.points.len(),
        4,
        "a cut path refuses one that would fit"
    );
}

#[test]
fn a_nan_point_is_refused() {
    let mut path = Path::new();
    path.move_to((f32::NAN, 0.0));
    assert!(path.verbs.is_empty(), "a move to NaN is refused");
    path.move_to((0.0, 0.0))
        .line_to((f32::INFINITY, 1.0))
        .quad_to((1.0, f32::NAN), (2.0, 2.0))
        .cubic_to((1.0, 1.0), (2.0, 2.0), (f32::NEG_INFINITY, 3.0));
    assert_eq!(
        path.verbs,
        [Verb::Move],
        "each add with a bad point is refused"
    );
    assert_eq!(path.points, [(0.0, 0.0)]);
    assert!(!path.is_cut(), "a refused point does not cut the path");
    path.line_to((4.0, 4.0));
    assert_eq!(path.verbs, [Verb::Move, Verb::Line], "later adds are kept");

    // A refused move ends the open subpath, so the next line does not join the old subpath
    // to a point the app meant to start a new one from.
    let mut path = Path::new();
    path.move_to((0.0, 0.0))
        .line_to((10.0, 0.0))
        .move_to((f32::NAN, 5.0))
        .line_to((20.0, 5.0))
        .close();
    assert_eq!(
        path.verbs,
        [Verb::Move, Verb::Line],
        "after a refused move a line or a close needs a new move"
    );
    assert!(!path.is_cut(), "a refused move does not cut the path");
    path.move_to((0.0, 5.0)).line_to((20.0, 5.0));
    assert_eq!(
        path.verbs,
        [Verb::Move, Verb::Line, Verb::Move, Verb::Line],
        "a valid move opens a subpath again"
    );
}

#[test]
fn bounds_hold_every_control_point() {
    assert_eq!(Path::new().bounds(), None, "an empty path has no bounds");
    let mut path = Path::new();
    path.move_to((0.0, 0.0))
        .cubic_to((-10.0, 50.0), (30.0, -20.0), (10.0, 10.0))
        .quad_to((12.0, 60.0), (5.0, 5.0));
    assert_eq!(
        path.bounds(),
        Some(PaintRect::new(-10.0, -20.0, 40.0, 80.0))
    );
    // A huge point is held to the layout's largest dp, so the bounds stay finite.
    let mut huge = Path::new();
    huge.move_to((-f32::MAX, 0.0)).line_to((f32::MAX, 1.0));
    let b = huge.bounds().expect("two points");
    assert_eq!((b.x, b.w), (-MAX_DP, 2.0 * MAX_DP));
    assert!(b.w.is_finite());
}

#[test]
fn debug_prints_counts_only() {
    let mut path = Path::new();
    path.move_to((123.5, 456.25))
        .cubic_to((7.0, 8.0), (9.0, 10.0), (11.0, 12.0))
        .close();
    let text = format!("{path:?}");
    assert_eq!(text, "Path { verbs: 3, points: 4 }");
    assert!(!text.contains("123"));
}

#[test]
fn close_without_move_is_refused() {
    let mut path = Path::new();
    path.close();
    path.line_to((1.0, 1.0))
        .quad_to((1.0, 1.0), (2.0, 2.0))
        .cubic_to((1.0, 1.0), (2.0, 2.0), (3.0, 3.0));
    assert!(path.verbs.is_empty(), "no subpath is open before a move");
    path.move_to((0.0, 0.0)).line_to((1.0, 0.0)).close();
    path.close().line_to((2.0, 2.0));
    assert_eq!(
        path.verbs,
        [Verb::Move, Verb::Line, Verb::Close],
        "a close ends the subpath: a second close or a line needs a new move"
    );
    assert!(!path.is_cut());
}
