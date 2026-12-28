//! Tests of the motion helpers, driven through a `TestApp`.

mod cross_fade;
mod heap;
mod show;
mod size;

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, Env, LayoutStyle, Rgba, Role, Semantics, View, Visual,
};
use framebind_test::{Finder, TestApp};

/// Counts the heap operations inside `framebind_test::heap::count`.
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;

/// The length of the tweens in the tests, in ms.
const TWEEN_MS: u32 = 250;

/// The frames a motion of [`TWEEN_MS`] runs for at 60 Hz. The first one moves nothing.
const TWEEN_FRAMES: u32 = 16;

/// The frames of the default spring until it ends 0.01 from its target: 332 ms.
const SPRING_FRAMES: u32 = 21;

/// The frames of the default spring over 100 dp (275 px) until it ends 1 px from its target: 390
/// ms.
const SIZE_SPRING_FRAMES: u32 = 25;

/// The frames of the default cross-fade.
const CROSS_FADE_FRAMES: u32 = 19;

const RED: Rgba = Rgba(255, 0, 0, 255);
const GREEN: Rgba = Rgba(0, 255, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 255, 255);
/// The box after the helper, which moves with the helper's size.
const YELLOW: Rgba = Rgba(255, 255, 0, 255);

/// A box shown by a test, with its size in dp.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Panel {
    label: &'static str,
    color: Rgba,
    width: u32,
    height: u32,
}

impl Hash for Panel {
    /// By the label alone, because a colour has no hash.
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.label.hash(state);
    }
}

const A: Panel = Panel {
    label: "A",
    color: RED,
    width: 200,
    height: 100,
};
const B: Panel = Panel {
    label: "B",
    color: GREEN,
    width: 100,
    height: 50,
};
const C: Panel = Panel {
    label: "C",
    color: BLUE,
    width: 120,
    height: 180,
};

/// The labels of the panels built and tapped, in order, and the element built last.
#[derive(Clone, Default)]
struct Log {
    built: Rc<RefCell<Vec<&'static str>>>,
    tapped: Rc<RefCell<Vec<&'static str>>>,
    newest: Rc<Cell<Option<ElementId>>>,
}

impl Log {
    /// `panel` as a button of its own size that records itself in this log.
    fn view(&self, panel: Panel) -> impl View + 'static + use<> {
        self.resizable(panel, move || (panel.width, panel.height))
    }

    /// [`Log::view`] with the width and height given by `size`.
    fn resizable<F: Fn() -> (u32, u32) + 'static>(
        &self,
        panel: Panel,
        size: F,
    ) -> impl View + 'static + use<F> {
        let log = self.clone();
        move |cx: &mut BuildCx| -> ElementId {
            log.built.borrow_mut().push(panel.label);
            let e = sized_box(cx, panel.color, size);
            cx.bind_semantics(e, move || Semantics {
                role: Role::Button,
                label: Some(panel.label.to_owned()),
                ..Semantics::default()
            });
            cx.on_tap(e, move || log.tapped.borrow_mut().push(panel.label));
            log.newest.set(Some(e));
            e
        }
    }
}

fn fixed_box(cx: &mut BuildCx, color: Rgba, width: u32, height: u32) -> ElementId {
    sized_box(cx, color, move || (width, height))
}

fn sized_box(cx: &mut BuildCx, color: Rgba, size: impl Fn() -> (u32, u32) + 'static) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || {
        let (width, height) = size();
        LayoutStyle {
            width: Dimension::Dp(width as f32),
            height: Dimension::Dp(height as f32),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(e, move || Visual::default().background(color));
    e
}

/// An app whose root, laid out as `layout`, holds `helper` and then the yellow box. Also returns
/// the environment of the build.
fn app_with<V: View>(layout: LayoutStyle, helper: impl FnOnce() -> V) -> (TestApp, Env) {
    let seen: Rc<Cell<Option<Env>>> = Rc::default();
    let given = Rc::clone(&seen);
    let app = TestApp::new(move || {
        let helper = helper();
        move |cx: &mut BuildCx| -> ElementId {
            given.set(Some(cx.env()));
            let root = cx.element();
            cx.bind_layout(root, move || layout);
            let helper = helper.build(cx);
            let after = fixed_box(cx, YELLOW, 10, 10);
            cx.set_children(root, &[helper, after]);
            root
        }
    });
    (app, seen.get().expect("built"))
}

/// The boxes of `color` in the last scene, as (opacity, [x, y, w, h] in dp). The channels of
/// `color` must be 0 or 255.
fn boxes(app: &TestApp, color: Rgba) -> Vec<(f32, [f32; 4])> {
    let on = [color.0, color.1, color.2].map(|channel| channel > 0);
    let scale = 2.75;
    app.scene()
        .quad_instances()
        .filter(|q| q.fill[3] > 0.0 && (0..3).all(|i| (q.fill[i] > 0.0) == on[i]))
        .map(|q| (q.fill[3], q.bounds.map(|px| px / scale)))
        .collect()
}

/// The panels drawn in the last scene, lowest first, as a string of "A", "B" and "C".
fn paint_order(app: &TestApp) -> String {
    app.scene()
        .quad_instances()
        .filter(|q| q.fill[3] > 0.0)
        .filter_map(
            |q| match [q.fill[0] > 0.0, q.fill[1] > 0.0, q.fill[2] > 0.0] {
                [true, false, false] => Some('A'),
                [false, true, false] => Some('B'),
                [false, false, true] => Some('C'),
                _ => None,
            },
        )
        .collect()
}

/// The opacity of the only box of `color`, 0 when none is drawn.
fn opacity(app: &TestApp, color: Rgba) -> f32 {
    let found = boxes(app, color);
    assert!(found.len() <= 1, "{} boxes of one colour", found.len());
    found.first().map_or(0.0, |b| b.0)
}

/// The position of the yellow box in dp. In a column `y` is the helper's height.
fn after_helper(app: &TestApp) -> (f32, f32) {
    let found = boxes(app, YELLOW);
    assert_eq!(found.len(), 1);
    (found[0].1[0], found[0].1[1])
}

fn reachable(app: &mut TestApp, panel: Panel) -> bool {
    app.shows(&Finder::label(panel.label))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[track_caller]
fn assert_close(a: f32, b: f32) {
    assert!(close(a, b), "{a} is not {b}");
}
