//! The heap operations of a styled focus ring (rule 11): a frame that draws a ring with its own
//! width, offset and gap makes none once the app is warm. The counting allocator is this
//! binary's global allocator, so it is its own test binary. `framebind-core` forbids `unsafe`
//! and cannot count, so these tests live here.

use framebind_core::{BuildCx, Dimension, Key, KeyEvent, LayoutStyle, Modifiers, Rgba, Visual};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const RING: Rgba = Rgba(10, 200, 30, 255);
const GAP: Rgba = Rgba(250, 250, 250, 255);
const NO_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// One tappable box with a styled ring, focused by a Tab, painted and at rest.
fn focused_with_ring() -> TestApp {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(60.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(button, || {
                Visual::default()
                    .radii([6.0; 4])
                    .focus_ring(RING)
                    .focus_ring_width(3.0)
                    .focus_ring_offset(2.0)
                    .focus_ring_gap(GAP)
            });
            cx.on_tap(button, || {});
            cx.set_children(root, &[button]);
            root
        }
    });
    assert!(app.app_mut().key_event(KeyEvent::new(Key::Tab, NO_KEYS)));
    app.settle();
    app
}

#[test]
fn styled_ring_frame_allocates_nothing() {
    assert!(heap::is_installed(), "the counting allocator counts");
    let mut app = focused_with_ring();
    // The gap and the ring are the scene's two quads: the frames below draw them.
    assert_eq!(app.scene().quad_instances().count(), 2, "gap and ring");
    // `assert_steady` repaints ten frames and counts the heap operations of each, because this
    // binary installs the counting allocator; the first run also warms the scene's lists.
    app.assert_steady();
    app.assert_steady();
}
