//! The heap operations of the density (rule 11): a change costs what any signal write that
//! reruns a binding costs, a value it already has costs none, and the frame after a change and
//! the steady frames make none, once the app is warm. The counting allocator
//! is this binary's global allocator, so it is its own test binary. `framebind-core` forbids
//! `unsafe` and cannot count, so these tests live here.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, Dimension, LayoutStyle, Rgba, Signal, TextStyle, Visual, signal,
};
use framebind_test::TestApp;
use framebind_test::heap::{CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

const INK: Rgba = Rgba(20, 20, 20, 255);
const LIGHT: Rgba = Rgba(240, 240, 240, 255);
const DARK: Rgba = Rgba(30, 30, 30, 255);

/// The heap operations of a signal write that reruns one binding: none. The new value takes the
/// old one's place in its box (`Signal::set`), and the write's walk and the binding's rerun
/// touch no heap, as the runtime keeps its lists' room (`reactive_heap.rs`,
/// `docs/architecture.md` §8; 10 before 2026-12-17, then 2, the box, before 2026-12-18).
const BINDING_WRITE_OPS: u64 = 0;

/// A box whose fill follows the density, a second box whose fill follows a plain flag (the
/// control), and a text, painted and at rest.
fn app_following_density() -> (TestApp, Signal<bool>) {
    let out: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let given = Rc::clone(&out);
    let mut app = TestApp::new(move || {
        let flag = signal(false);
        given.set(Some(flag));
        move |cx: &mut BuildCx| {
            let env = cx.env();
            let root = cx.element();
            let by_density = cx.element();
            cx.bind_layout(by_density, || sized(200.0, 100.0));
            cx.bind_visual(by_density, move || {
                let fill = if env.density.get() == Density::Compact {
                    DARK
                } else {
                    LIGHT
                };
                Visual::default().background(fill)
            });
            let by_flag = cx.element();
            cx.bind_layout(by_flag, || sized(200.0, 100.0));
            cx.bind_visual(by_flag, move || {
                Visual::default().background(if flag.get() { DARK } else { LIGHT })
            });
            let label = cx.text(|| "Density".to_owned(), || (TextStyle::new(16.0), INK));
            cx.set_children(root, &[by_density, by_flag, label]);
            root
        }
    });
    app.settle();
    (app, out.get().expect("built"))
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// Warms the app: each value of the density and of the flag is written once, so what a rerun
/// reuses is set up.
fn warmed() -> (TestApp, Signal<bool>) {
    let (mut app, flag) = app_following_density();
    for density in [Density::Compact, Density::Touch] {
        app.app_mut().set_density(density);
        app.settle();
    }
    for value in [true, false] {
        app.update(|| flag.set(value));
        app.settle();
    }
    (app, flag)
}

#[test]
fn set_density_costs_one_binding_write() {
    let (mut app, flag) = warmed();
    let ((), control) = count(|| app.update(|| flag.set(true)));
    assert_eq!(control, BINDING_WRITE_OPS, "the control write");
    app.settle();
    let ((), ops) = count(|| app.app_mut().set_density(Density::Compact));
    assert_eq!(ops, control, "set_density with a change");
}

#[test]
fn equal_density_allocates_nothing() {
    let (mut app, _) = warmed();
    let ((), ops) = count(|| app.app_mut().set_density(Density::Touch));
    assert_eq!(ops, 0, "set_density with the value it has");
    app.assert_steady();
}

#[test]
fn frame_after_density_change_allocates_nothing() {
    let (mut app, _) = warmed();
    app.app_mut().set_density(Density::Compact);
    let (drawn, ops) = count(|| app.frame());
    assert!(drawn, "the change draws a frame");
    assert_eq!(ops, 0, "the frame after a change");
    app.assert_steady();
}
