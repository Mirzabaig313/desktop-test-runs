//! `count` in a test binary whose global allocator is the system's: it refuses, so a
//! test cannot pass by measuring nothing.

use framebind_test::heap::{count, is_installed};
use framebind_test::{FRAME_NS, TestApp};

#[test]
fn the_allocator_is_not_installed() {
    assert!(!is_installed());
}

#[test]
#[should_panic(
    expected = "framebind_test::heap::CountingAllocator is not this test binary's global allocator"
)]
fn count_panics_without_the_allocator() {
    count(|| ());
}

#[test]
fn assert_steady_runs_without_the_allocator() {
    let mut app = TestApp::new(|| |cx: &mut framebind_core::BuildCx| cx.element());
    app.assert_steady();
    assert!(app.now_ns() > FRAME_NS);
}
