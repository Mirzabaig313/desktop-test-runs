//! A `Path` wipes its points before their memory is freed: when it drops, when it grows, and in a
//! clone. The marker is the bytes of the points, so these tests do not see the path's verbs or what
//! a canvas makes from the path.

use framebind_core::{MAX_DP, PaintRect, Path};
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The bytes of four points `(v, v)`. Each `v` is a little-endian `f32` of four printable bytes,
/// whose last one is a digit, so `v` is a small positive number.
const MARKER: &str = "Sig1Sig1nat2nat2ure3ure3Pth4Pth4";

/// The `i`th of the marker's points, read from the literal so that no heap copy is made.
fn point(i: usize) -> (f32, f32) {
    let at = 8 * (i % 4);
    let bytes = &MARKER.as_bytes()[at..at + 4];
    let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    (v, v)
}

/// A path through `points` points that repeat the marker's four in order.
fn marked(points: usize) -> Path {
    let mut path = Path::new();
    path.move_to(point(0));
    for i in 1..points {
        path.line_to(point(i));
    }
    path
}

#[test]
fn the_marker_points_are_kept_exactly() {
    for i in 0..4 {
        let (v, _) = point(i);
        assert!(v.is_finite() && v > 0.0 && v <= MAX_DP, "{i}: {v}");
        let mut path = Path::new();
        path.move_to(point(i));
        assert_eq!(
            path.bounds(),
            Some(PaintRect::new(v, v, 0.0, 0.0)),
            "{i}: the path keeps the point's bits"
        );
    }
}

#[test]
fn a_dropped_path_frees_no_marker() {
    let path = marked(8);
    let ((), freed) = watch(MARKER, || drop(path));
    assert_eq!(freed, 0, "the points were freed unwiped");
}

#[test]
fn a_growing_path_frees_no_marker() {
    // With 64 points the list grows several times and leaves a block with the marker each time.
    let (path, freed) = watch(MARKER, || marked(64));
    assert_eq!(freed, 0, "a block left behind by growth held the points");
    let ((), freed) = watch(MARKER, || drop(path));
    assert_eq!(freed, 0, "the grown points were freed unwiped");
}

#[test]
fn a_cloned_path_frees_no_marker() {
    let path = marked(8);
    let ((), freed) = watch(MARKER, || {
        let copy = path.clone();
        drop(copy);
        drop(path);
    });
    assert_eq!(freed, 0, "a clone or its original was freed unwiped");
}
