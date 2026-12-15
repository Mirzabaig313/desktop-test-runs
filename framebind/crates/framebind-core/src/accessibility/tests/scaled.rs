//! Accessibility inside a scaled subtree: a node's bounds are the box it is drawn in, an editor's
//! text runs are too, and a click at a box's centre reaches the drawn centre. A tree with no
//! scale has the bounds it always had.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Rect, Role as AkRole};
use framebind_layout::{LayoutStyle, Offsets, Position};
use framebind_text::EditBuffer;

use super::{click_on, colors, config, node_of, painted, painter, runs_of, sized, style, tree_of};
use crate::{App, BuildCx, ElementId, InputKind, Semantics, TextInputConfig, Transform, signal};

/// An absolutely placed box at `(x, y)` dp.
fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        ..sized(w, h)
    }
}

/// A 400 × 600 dp window at `scale` px per dp: a root, and in it a 200 × 200 dp holder at
/// (0, 0), bound to `transform` when there is one, that holds what `build` makes.
fn scaled_app(
    scale: f32,
    transform: Option<Transform>,
    build: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_layout(holder, || placed(0.0, 0.0, 200.0, 200.0));
            if let Some(t) = transform {
                cx.bind_transform(holder, move || t);
            }
            let kids = build(cx);
            cx.set_children(holder, &kids);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (600.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some());
    app
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// A button of 100 × 100 dp at (0, 0) with a tap handler.
fn button(cx: &mut BuildCx) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
    cx.on_tap(e, || {});
    e
}

#[test]
fn a_scaled_buttons_node_has_the_drawn_box() {
    let made = Rc::new(Cell::new(None));
    let m = made.clone();
    let mut app = scaled_app(1.0, Some(Transform::scale(0.5)), move |cx| {
        let b = button(cx);
        m.set(Some(b));
        vec![b]
    });
    let b = made.get().expect("built");
    let update = tree_of(&mut app);
    let (_, n) = node_of(&app, &update, b);
    assert_eq!(n.role(), AkRole::Button);
    // Laid out at (0, 0, 100, 100) in the holder; drawn at half size about its centre.
    assert_eq!(n.bounds(), Some(rect(50.0, 50.0, 100.0, 100.0)));
    assert_eq!(n.bounds(), Some(painted(&app, b)));
}

#[test]
fn an_unscaled_tree_has_the_bounds_it_had() {
    // Frames that are not exact in `f32`, at a density that is not a whole number.
    let bounds = |transform: Option<Transform>| {
        let made = Rc::new(Cell::new(None));
        let m = made.clone();
        let mut app = scaled_app(3.25, transform, move |cx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(5.3, 7.7, 149.7, 139.1));
            cx.on_tap(e, || {});
            m.set(Some(e));
            vec![e]
        });
        let e = made.get().expect("built");
        let update = tree_of(&mut app);
        let (_, n) = node_of(&app, &update, e);
        (
            n.bounds().expect("bounds"),
            app.hit_box(e).expect("painted"),
        )
    };
    let plain = bounds(None);
    assert_eq!(bounds(Some(Transform::IDENTITY)), plain);
    assert_eq!(bounds(Some(Transform::scale(1.0))), plain);
    assert_eq!(plain.1, (5.3, 7.7, 149.7, 139.1));
    assert_eq!(
        plain.0,
        rect(
            f64::from(5.3_f32),
            f64::from(7.7_f32),
            f64::from(5.3_f32) + f64::from(149.7_f32),
            f64::from(7.7_f32) + f64::from(139.1_f32)
        )
    );
}

/// A one-line text input of `text` at (20, 30) dp, 150 × 40 dp, that is its own editor.
fn editor_in_holder(cx: &mut BuildCx, text: &str) -> ElementId {
    let e = cx.text(String::new, style);
    cx.bind_layout(e, || placed(20.0, 30.0, 150.0, 40.0));
    let buffer = signal(EditBuffer::new(text));
    let editable = cx.editable(e, buffer, || false, || false, colors);
    cx.text_input(
        e,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(|| config(InputKind::Text)),
            on_action: None,
            on_menu: None,
        },
    );
    e
}

/// The bounds of the text runs of an editor of "hello world" in the holder, and of the editor.
fn run_bounds(transform: Option<Transform>) -> (Vec<Rect>, Rect) {
    let made = Rc::new(Cell::new(None));
    let m = made.clone();
    let mut app = scaled_app(1.0, transform, move |cx| {
        let e = editor_in_holder(cx, "hello world");
        m.set(Some(e));
        vec![e]
    });
    let e = made.get().expect("built");
    let update = tree_of(&mut app);
    let (_, n) = node_of(&app, &update, e);
    let runs = runs_of(&update, n)
        .iter()
        .map(|(_, r)| r.bounds().expect("a run has bounds"))
        .collect();
    (runs, n.bounds().expect("the field has bounds"))
}

/// A point of the holder's content under a scale of 0.5 about its centre (100, 100).
fn halved(v: f64) -> f64 {
    100.0 + 0.5 * (v - 100.0)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_scaled_editors_runs_have_drawn_bounds() {
    let (plain_runs, plain_field) = run_bounds(None);
    let (runs, field) = run_bounds(Some(Transform::scale(0.5)));
    assert_eq!(runs.len(), plain_runs.len());
    assert!(!runs.is_empty());
    for (r, p) in runs.iter().zip(&plain_runs) {
        let drawn = rect(halved(p.x0), halved(p.y0), halved(p.x1), halved(p.y1));
        assert!(
            near(r.x0, drawn.x0)
                && near(r.y0, drawn.y0)
                && near(r.x1, drawn.x1)
                && near(r.y1, drawn.y1),
            "{r:?} against {drawn:?}"
        );
    }
    assert!(near(field.x0, halved(plain_field.x0)) && near(field.x1, halved(plain_field.x1)));
}

#[test]
fn an_unscaled_editors_runs_keep_their_bounds() {
    let (plain, _) = run_bounds(None);
    assert_eq!(run_bounds(Some(Transform::IDENTITY)).0, plain);
    assert_eq!(run_bounds(Some(Transform::scale(1.0))).0, plain);
}

#[test]
fn a_click_lands_on_the_drawn_centre() {
    let got: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let g = got.clone();
    let made = Rc::new(Cell::new(None));
    let m = made.clone();
    let mut app = scaled_app(2.0, Some(Transform::scale(0.5)), move |cx| {
        let e = cx.element();
        cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
        let g = g.clone();
        cx.on_tap_at(e, move |x, y| g.borrow_mut().push((x, y)));
        cx.bind_semantics(e, || Semantics {
            label: Some("Go".into()),
            ..Semantics::default()
        });
        m.set(Some(e));
        vec![e]
    });
    let e = made.get().expect("built");
    tree_of(&mut app);
    assert!(click_on(&mut app, e));
    // The middle of the box in its own dp, not of the drawn half-size one.
    assert_eq!(*got.borrow(), [(50.0, 50.0)]);
}
