//! The heap operations of the keyboard's inset (rule 11): a change with the frame that draws it
//! costs what any signal write that reruns a binding costs, an equal value with its frame costs
//! none, and the steady frames after make none, once the app is warm. The counting allocator is
//! this binary's global allocator, so it is its own test binary. `framebind-core` forbids
//! `unsafe` and cannot count, so these tests live here.

use framebind_core::{BuildCx, Dimension, LayoutStyle, Rgba, TextStyle, Visual};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 20, 20, 255);
const LIGHT: Rgba = Rgba(240, 240, 240, 255);
const DARK: Rgba = Rgba(30, 30, 30, 255);

/// The keyboard's height on a phone in portrait, in dp.
const KEYBOARD_DP: f32 = 300.0;

/// The heap operations of a signal write that reruns one binding: none. The new value takes the
/// old one's place in its box (`Signal::set`), and the write's walk and the binding's rerun
/// touch no heap, as the runtime keeps its lists' room (`reactive_heap.rs`,
/// `docs/architecture.md` §8; 10 before 2026-12-17, then 2, the box, before 2026-12-18).
/// The number `density_heap.rs` pins for the same kind of write.
const BINDING_WRITE_OPS: u64 = 0;

/// A box whose fill follows whether the keyboard is up, and a text, painted and at rest.
fn app_following_keyboard() -> TestApp {
    let mut app = TestApp::new(|| {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            let root = cx.element();
            let bar = cx.element();
            cx.bind_layout(bar, || LayoutStyle {
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(80.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(bar, move || {
                let up = env.keyboard_inset.get() > 0.0;
                Visual::default().background(if up { DARK } else { LIGHT })
            });
            let label = cx.text(|| "Keyboard".to_owned(), || (TextStyle::new(16.0), INK));
            cx.set_children(root, &[bar, label]);
            root
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    app.settle();
    // Warm: each value is written once, so what a rerun reuses is set up.
    for inset in [KEYBOARD_DP, 0.0] {
        app.app_mut().set_keyboard_inset(inset);
        app.settle();
    }
    app
}

#[test]
fn keyboard_inset_change_costs_one_binding_write() {
    let mut app = app_following_keyboard();
    let (drawn, ops) = count(|| {
        app.app_mut().set_keyboard_inset(KEYBOARD_DP);
        app.frame()
    });
    assert!(drawn, "the change draws a frame");
    assert_eq!(ops, BINDING_WRITE_OPS, "the change and its frame");
    app.assert_steady();
}

#[test]
fn equal_keyboard_inset_allocates_nothing() {
    let mut app = app_following_keyboard();
    let (drawn, ops) = count(|| {
        app.app_mut().set_keyboard_inset(0.0);
        app.frame()
    });
    assert!(!drawn, "the same value draws no frame");
    assert_eq!(ops, 0, "the same value and its frame");
    app.assert_steady();
}
