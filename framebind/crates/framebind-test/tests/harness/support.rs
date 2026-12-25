//! Views the harness's tests share, built from `framebind-core` only (the harness must not use
//! `framebind-widgets`, and its tests check it from the same side).

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, Offsets, Position, Rgba, Role, Semantics, Signal,
    Visual, signal,
};
use framebind_test::TestApp;

/// A box at (`x`, `y`) with a size, all in dp, placed over its parent.
pub fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// A grey fill, so the element paints a quad.
pub fn filled() -> Visual {
    Visual::default().background(Rgba(200, 200, 200, 255))
}

/// A painted element of `size` (w, h) at `at` (x, y), in dp, with `semantics`.
pub fn item(cx: &mut BuildCx, semantics: Semantics, at: (f32, f32), size: (f32, f32)) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(at.0, at.1, size.0, size.1));
    cx.bind_visual(e, filled);
    cx.bind_semantics(e, move || semantics.clone());
    e
}

/// A painted, labelled button of `size` (w, h) at `at` (x, y), in dp, that runs `on_tap`.
pub fn button(
    cx: &mut BuildCx,
    label: &str,
    at: (f32, f32),
    size: (f32, f32),
    on_tap: impl FnMut() + 'static,
) -> ElementId {
    let semantics = Semantics {
        role: Role::Button,
        label: Some(label.to_owned()),
        ..Semantics::default()
    };
    let e = item(cx, semantics, at, size);
    cx.on_tap(e, on_tap);
    e
}

/// A root element over the viewport holding `children`.
pub fn screen(cx: &mut BuildCx, children: &[ElementId]) -> ElementId {
    let root = cx.element();
    cx.set_children(root, children);
    root
}

/// A screen with one box, 10 dp wide plus a signal's value, so a change of the signal is a
/// frame the scene shows (the width of its quad).
pub fn width_box(cx: &mut BuildCx, width: Signal<u32>) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(0.0, 0.0, 10.0 + width.get() as f32, 10.0));
    cx.bind_visual(e, filled);
    screen(cx, &[e])
}

/// An app that shows one `width_box`, and the signal that sizes it (made in the app's runtime).
pub fn width_app() -> (TestApp, Signal<u32>) {
    let slot: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let keep = slot.clone();
    let app = TestApp::new(move || {
        let width = signal(0_u32);
        keep.set(Some(width));
        move |cx: &mut BuildCx| width_box(cx, width)
    });
    (app, slot.get().expect("the root ran"))
}

/// The width in px of the first quad the scene holds.
pub fn first_quad_width(app: &TestApp) -> f32 {
    testing::instances(app.scene()).quads[0].bounds[2]
}

/// What `f` panics with, as text.
pub fn panic_message(f: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("the closure was meant to panic");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .expect("a text payload")
}
