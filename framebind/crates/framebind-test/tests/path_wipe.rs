//! A `Path`'s points are wiped before their block is freed: when the path drops, when it grows
//! past its capacity, and when a clone and the path both drop. The spy allocator is this
//! binary's global allocator, so it is its own test binary; `watch` counts the blocks freed
//! holding the marker.
//!
//! The marker is the points' bytes, so it shows only the point list: the verbs, the caller's
//! own copies of the points and the command list a canvas maps from the path are not watched.

use framebind_core::{MAX_DP, PaintRect, Path};
use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The bytes of four points `(v, v)`, each `v` one little-endian `f32` of four printable
/// bytes, written twice: the block holds the marker whichever order a tuple keeps its fields
/// in. Each fourth byte (an `f32`'s top byte) is a digit, so every `v` is a small, finite,
/// positive number that the path keeps as it is (checked in `the_marker_points_are_kept_exactly`).
/// A `'static` literal: the heap copies of it are the path's own.
const MARKER: &str = "Sig1Sig1nat2nat2ure3ure3Pth4Pth4";

/// The `i`th of the marker's four points, read from the literal, so no heap copy is made.
fn point(i: usize) -> (f32, f32) {
    let at = 8 * (i % 4);
    let bytes = &MARKER.as_bytes()[at..at + 4];
    let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    (v, v)
}

/// A path of a move and lines through the marker's points, `points` in all, in order, so
/// each run of four holds the marker.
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
    // 64 points: the point list passes capacities of 4, 8, 16 and 32 points, each a block
    // that holds the marker when the list moves to a larger one.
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
