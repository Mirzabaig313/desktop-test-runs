//! What a steady frame's shape is held to: the last frame's counts, and the room of the frame two
//! back, drawn in the same scene buffer, since steady frames take turns in the test app's scene
//! and the app's spare.

use super::same_scene;

/// A shape: the counts of each kind, then the room of each kind.
fn shape(counts: [usize; 2], room: [usize; 2]) -> Vec<usize> {
    counts.into_iter().chain(room).collect()
}

/// Whether steady frames `shapes` (frame 1 first) each match the reference of their buffer.
fn all_match(references: &[Vec<usize>; 2], shapes: &[Vec<usize>]) -> bool {
    (1..).zip(shapes).all(|(n, s)| same_scene(references, n, s))
}

#[test]
fn two_buffers_of_different_room_pass() {
    // One buffer grew to 128 quads while a busier frame was drawn in it; the other kept 64.
    let (big, small) = (shape([32, 4], [128, 8]), shape([32, 4], [64, 8]));
    let references = [small.clone(), big.clone()];
    let frames = [big.clone(), small.clone(), big, small];
    assert!(all_match(&references, &frames));
}

#[test]
fn a_count_change_in_one_buffer_fails() {
    let (big, small) = (shape([32, 4], [128, 8]), shape([32, 4], [64, 8]));
    let references = [small.clone(), big.clone()];
    let frames = [big, shape([33, 4], [64, 8])];
    assert!(!all_match(&references, &frames));
}

#[test]
fn a_room_change_in_one_buffer_fails() {
    let (big, small) = (shape([32, 4], [128, 8]), shape([32, 4], [64, 8]));
    let references = [small.clone(), big.clone()];
    // The second buffer grows between two of its own frames.
    let frames = [big.clone(), small, big, shape([32, 4], [128, 8])];
    assert!(!all_match(&references, &frames));
}

#[test]
fn a_count_that_alternates_between_buffers_fails() {
    // A quad drawn on every other frame: each buffer always holds the same counts as its own
    // earlier frame, but not the last frame's.
    let (with, without) = (shape([33, 4], [64, 8]), shape([32, 4], [64, 8]));
    let references = [without.clone(), with.clone()];
    let frames = [with, without];
    assert!(!all_match(&references, &frames));
}
