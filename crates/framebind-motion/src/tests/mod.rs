//! The motion helpers driven through a `TestApp`: what a frame draws, what a finger, the focus
//! and a screen reader reach, and what a frame costs.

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

/// The test binary's allocator: it counts the heap operations a test thread makes inside
/// `framebind_test::heap::count`.
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;

/// The length the tests give a tween, in ms; the helpers' own defaults are Compose's (a spring,
/// and 300 ms for a cross-fade).
const TWEEN_MS: u32 = 250;

/// The frames, at the 60 Hz of `TestApp::frame`, in which a motion of [`TWEEN_MS`] started by
/// `TestApp::update` runs: the first steps by 0, and the last shows its end.
const TWEEN_FRAMES: u32 = 16;

/// The frames in which Compose's spring (stiffness 400, no bounce) runs, from the one that
/// shows the start to the one that shows the end, 0.01 from it: 332 ms.
const SPRING_FRAMES: u32 = 21;

/// The frames in which Compose's spring moves a box by 100 dp (275 px), from the one that shows
/// the start to the one that shows the end, 1 px from it: 390 ms.
const SIZE_SPRING_FRAMES: u32 = 25;

/// The same for the default cross-fade, 300 ms ([`DEFAULT_MOTION_MS`](crate::DEFAULT_MOTION_MS)).
const CROSS_FADE_FRAMES: u32 = 19;

const RED: Rgba = Rgba(255, 0, 0, 255);
const GREEN: Rgba = Rgba(0, 255, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 255, 255);
/// The box after the helper, which moves with the helper's size.
const YELLOW: Rgba = Rgba(255, 255, 0, 255);

/// One box a test shows: its label, its colour and its size in dp.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Panel {
    label: &'static str,
    color: Rgba,
    width: u32,
    height: u32,
}

impl Hash for Panel {
    /// By the label alone: a colour has no hash.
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

/// What the panels of one app did: the label of each one built, and of each one tapped, in
/// order, and the element of the one built last.
#[derive(Clone, Default)]
struct Log {
    built: Rc<RefCell<Vec<&'static str>>>,
    tapped: Rc<RefCell<Vec<&'static str>>>,
    newest: Rc<Cell<Option<ElementId>>>,
}

impl Log {
    /// `panel` as a button of its own size that writes itself to this log.
    fn view(&self, panel: Panel) -> impl View + 'static + use<> {
        self.resizable(panel, move || (panel.width, panel.height))
    }

    /// `panel` as [`Log::view`] builds it, but as wide and high as `size` says.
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

/// An app whose root, laid out as `layout`, holds `helper` and then the yellow box, with the
/// environment its build saw.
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

/// The boxes filled with `color` (which has channels of 0 and 255 only) in the last scene, as
/// (opacity, [x, y, w, h] in dp).
fn boxes(app: &TestApp, color: Rgba) -> Vec<(f32, [f32; 4])> {
    let on = [color.0, color.1, color.2].map(|channel| channel > 0);
    let scale = 2.75;
    app.scene()
        .quad_instances()
        .filter(|q| q.fill[3] > 0.0 && (0..3).all(|i| (q.fill[i] > 0.0) == on[i]))
        .map(|q| (q.fill[3], q.bounds.map(|px| px / scale)))
        .collect()
}

/// The panels drawn in the last scene, lowest first, as "A", "B" and "C" (each is one quad).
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

/// The opacity the one box of `color` is drawn with, 0 when none is drawn.
fn opacity(app: &TestApp, color: Rgba) -> f32 {
    let found = boxes(app, color);
    assert!(found.len() <= 1, "{} boxes of one colour", found.len());
    found.first().map_or(0.0, |b| b.0)
}

/// Where the yellow box after the helper is drawn, as (x, y) in dp: in a column, `y` is the
/// helper's height.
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
