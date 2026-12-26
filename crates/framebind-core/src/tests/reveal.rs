//! Reveals: a scroller asked again for a field it could not show, and the room a field asks for
//! below its caret.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Dimension, Edges, LayoutStyle, Offsets, Position};
use framebind_text::EditBuffer;

use super::{FRAME_NS, INK, body, painter, placed, sized, slot, take};
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, InputConfig, InputKind, Signal,
    TextInputConfig, Transform, Visual, reveal_focus_again, signal,
};

/// A 200 dp tall scroll viewport at the top whose content holds a one-line field at
/// `field_top` (dp, in the content), and the reveals the viewport is asked for.
struct Revealing {
    app: App,
    asks: Rc<RefCell<Vec<(f32, f32)>>>,
    /// Whether the viewport's reveal handler scrolls (it refuses, as during a drag, when not).
    obeys: Rc<Cell<bool>>,
    offset: Signal<f32>,
    field_top: Signal<f32>,
    /// The field's `bind_reveal_below` value, 0 at the start.
    below: Signal<f32>,
    focus: Signal<Option<ElementId>>,
    field: ElementId,
}

/// A one-line text input "hello" at (20, `top`) in its parent, 300 × 40 dp, whose reveal
/// reaches `below` dp further down (`BuildCx::bind_reveal_below`).
fn text_input_at(cx: &mut BuildCx, top: Signal<f32>, below: Signal<f32>) -> ElementId {
    let buffer = signal(EditBuffer::new("hello"));
    let text = cx.text(String::new, body);
    cx.bind_layout(text, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(20.0),
            top: Some(top.get()),
            ..Offsets::default()
        },
        width: Dimension::Dp(300.0),
        height: Dimension::Dp(40.0),
        padding: Edges::all(4.0),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: INK,
            selection: INK,
            composing: INK,
        },
    );
    cx.text_input(
        text,
        TextInputConfig::new(editable, buffer, || InputConfig {
            kind: InputKind::Text,
            action: EnterAction::Done,
            suggestions: true,
            capitalize: Capitalize::Sentences,
            read_only: false,
            copy_allowed: true,
            autofill: None,
        }),
    );
    cx.bind_reveal_below(text, move || below.get());
    text
}

fn revealing(field_top: f32) -> Revealing {
    let asks: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let obeys = Rc::new(Cell::new(true));
    let (a, o) = (asks.clone(), obeys.clone());
    let made = slot::<(
        Signal<f32>,
        Signal<f32>,
        Signal<f32>,
        Signal<Option<ElementId>>,
        ElementId,
    )>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let offset = signal(0.0_f32);
            let top = signal(field_top);
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 0.0, 400.0, 200.0));
            cx.bind_visual(viewport, || Visual {
                clip: true,
                ..Visual::default()
            });
            cx.bind_transform(viewport, move || Transform::translate(0.0, -offset.get()));
            cx.on_reveal(viewport, move |t, b| {
                a.borrow_mut().push((t, b));
                if o.get() {
                    let now = offset.get_untracked();
                    if t < 0.0 {
                        offset.set(now + t);
                    } else if b > 200.0 {
                        offset.set(now + b - 200.0);
                    }
                }
            });
            let content = cx.element();
            cx.bind_layout(content, || sized(400.0, 2_000.0));
            let below = signal(0.0_f32);
            let text = text_input_at(cx, top, below);
            cx.set_children(content, &[text]);
            cx.set_children(viewport, &[content]);
            cx.set_children(root, &[viewport]);
            m.set(Some((offset, top, below, cx.env().focus, text)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (offset, field_top, below, focus, field) = take(&made);
    Revealing {
        app,
        asks,
        obeys,
        offset,
        field_top,
        below,
        focus,
        field,
    }
}

impl Revealing {
    fn asks(&self) -> Vec<(f32, f32)> {
        self.asks.borrow().clone()
    }

    fn focus_field(&mut self) {
        let (focus, field) = (self.focus, self.field);
        self.app.update(|| focus.set(Some(field)));
    }
}

#[test]
fn a_culled_fields_retry_gets_a_frame_of_its_own() {
    // Culled: 500 dp down a 200 dp viewport. The viewport refuses (a finger drags it).
    let mut r = revealing(500.0);
    r.obeys.set(false);
    r.focus_field();
    let f = r.app.frame(FRAME_NS).expect("the focus move wants a frame");
    assert_eq!(r.asks().len(), 1, "its whole box, from the layout");
    assert!(
        f.wants_next,
        "the retry does not wait for whatever paints next"
    );
    r.app.frame(2 * FRAME_NS).expect("the retry's frame");
    assert_eq!(r.asks().len(), 2, "asked again after that paint");
    let f = r.app.frame(3 * FRAME_NS);
    assert!(
        f.is_none_or(|f| !f.wants_next),
        "no third ask, no more frames"
    );
    assert_eq!(r.asks().len(), 2);
}

#[test]
fn a_retry_is_dropped_once_something_else_moved_the_scroller() {
    let mut r = revealing(500.0);
    r.obeys.set(false);
    r.focus_field();
    r.app.frame(FRAME_NS).expect("frame");
    assert_eq!(r.asks().len(), 1);
    // The app jumps the scroller before the retry's frame: the retry would undo it.
    let offset = r.offset;
    r.app.update(|| offset.set(40.0));
    r.app.frame(2 * FRAME_NS).expect("the jump's frame");
    r.app.frame(3 * FRAME_NS);
    assert_eq!(r.asks().len(), 1, "not asked again over the jump");
    assert_eq!(r.app.update(|| offset.get_untracked()), 40.0);
}

#[test]
fn reveal_focus_again_asks_for_where_the_field_is_now() {
    let mut r = revealing(50.0);
    r.focus_field();
    r.app.frame(FRAME_NS).expect("frame");
    assert_eq!(r.asks().len(), 1, "focusing it reveals its caret");
    let first = r.asks()[0];
    // The field moves inside the content with no change to its text: nothing asks.
    let top = r.field_top;
    r.app.update(|| top.set(120.0));
    let mut t = 2;
    while r.app.frame(t * FRAME_NS).is_some_and(|f| f.wants_next) && t < 10 {
        t += 1;
    }
    assert_eq!(r.asks().len(), 1);
    // A scroller that refused a reveal during a drag asks for one at the release.
    r.app.update(reveal_focus_again);
    assert!(
        r.app.frame((t + 1) * FRAME_NS).is_some(),
        "the request wants a frame"
    );
    let asks = r.asks();
    assert_eq!(asks.len(), 2, "{asks:?}");
    assert_eq!(
        asks[1].0 - first.0,
        70.0,
        "the caret where the field is now"
    );
    assert_eq!(asks[1].1 - first.1, 70.0);
}

/// The field's own room below the caret (`BuildCx::bind_reveal_below`, for its error line) is added
/// to the bottom of the reveal it asks for, and a bad value counts as 0.
#[test]
fn a_reveal_reaches_the_room_the_field_asks_for_below_its_caret() {
    let ask = |below: f32| {
        let mut r = revealing(20.0);
        r.obeys.set(false);
        let b = r.below;
        r.app.update(move || b.set(below));
        r.focus_field();
        r.app.frame(FRAME_NS).expect("the focus move wants a frame");
        r.asks()[0]
    };
    let (top, bottom) = ask(0.0);
    assert_eq!(ask(30.0), (top, bottom + 30.0), "30 dp more below");
    assert_eq!(ask(-5.0), (top, bottom), "a negative value counts as 0");
    assert_eq!(ask(f32::NAN), (top, bottom), "so does NaN");
}

/// The reveals a viewport is asked for.
type Asks = Rc<RefCell<Vec<(f32, f32)>>>;

/// A viewport 400 × 200 dp at the top that is the reveal target, and in its content a wrapper
/// bound to `transform` (400 × 800 dp at (0, 100), top-left pivot) that holds the field at
/// (20, 40) of the wrapper. Returns the app, the field and the reveals the viewport is asked
/// for.
fn reveal_in_wrapper(transform: Transform) -> (App, ElementId, Asks) {
    let asks: Asks = Rc::default();
    let a = asks.clone();
    let made = slot::<(ElementId, Signal<Option<ElementId>>)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 0.0, 400.0, 200.0));
            cx.bind_visual(viewport, || Visual {
                clip: true,
                ..Visual::default()
            });
            let a = a.clone();
            cx.on_reveal(viewport, move |t, b| a.borrow_mut().push((t, b)));
            let wrapper = cx.element();
            cx.bind_layout(wrapper, || placed(0.0, 100.0, 400.0, 800.0));
            cx.bind_transform(wrapper, move || transform);
            let top = signal(40.0_f32);
            let field = text_input_at(cx, top, signal(0.0_f32));
            cx.set_children(wrapper, &[field]);
            cx.set_children(viewport, &[wrapper]);
            cx.set_children(root, &[viewport]);
            m.set(Some((field, cx.env().focus)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (field, focus) = take(&made);
    app.update(move || focus.set(Some(field)));
    app.frame(FRAME_NS).expect("the focus move wants a frame");
    (app, field, asks)
}

#[test]
fn a_scaled_reveal_aims_at_the_drawn_caret() {
    let margin = crate::app::REVEAL_MARGIN_DP;
    let (app, field, asks) = reveal_in_wrapper(Transform::scale_about(0.5, (0.0, 0.0)));
    let (top, bottom) = asks.borrow()[0];
    // The field is laid out at (20, 40) in the wrapper and drawn at (10, 120): half its offset
    // in the wrapper, which is itself at 100. Its caret, 4 dp down and 20 dp tall as laid out,
    // is drawn 2 dp down and 10 dp tall.
    let (_, drawn_top, _, drawn_height) = app.hit_box(field).expect("painted");
    assert_eq!((drawn_top, drawn_height), (120.0, 20.0));
    assert_eq!(top + margin, drawn_top + 2.0);
    assert_eq!(bottom - margin, drawn_top + 2.0 + 10.0);
}

#[test]
fn an_unscaled_reveal_aims_where_it_did() {
    let margin = crate::app::REVEAL_MARGIN_DP;
    for transform in [Transform::IDENTITY, Transform::scale(1.0)] {
        let (app, field, asks) = reveal_in_wrapper(transform);
        let (top, bottom) = asks.borrow()[0];
        let (_, drawn_top, _, _) = app.hit_box(field).expect("painted");
        assert_eq!(drawn_top, 140.0);
        assert_eq!(top + margin, drawn_top + 4.0);
        assert_eq!(bottom - margin, drawn_top + 4.0 + 20.0);
    }
}

#[test]
fn a_scaled_reveal_follows_pivot_and_translation() {
    let margin = crate::app::REVEAL_MARGIN_DP;
    // Half size about a point 80 dp down the wrapper (a tenth of its height), then 12 dp down:
    // the field laid out at (20, 40) goes to 80 + 0.5 * (40 - 80) + 12 in the wrapper, which is
    // at 100.
    let transform = Transform::scale_about(0.5, (0.5, 0.1)).then_translate(0.0, 12.0);
    let (app, field, asks) = reveal_in_wrapper(transform);
    let (top, bottom) = asks.borrow()[0];
    let (_, drawn_top, _, drawn_height) = app.hit_box(field).expect("painted");
    assert_eq!((drawn_top, drawn_height), (172.0, 20.0));
    assert_eq!(top + margin, drawn_top + 2.0);
    assert_eq!(bottom - margin, drawn_top + 2.0 + 10.0);
}

/// What covers the window is drawn at the window's corner, so scrolling the page it is built in moves
/// none of it: a field in it asks that page's scroller for nothing.
#[test]
fn a_field_in_a_window_cover_reveals_nothing() {
    let asks: Rc<Cell<u32>> = Rc::default();
    let a = Rc::clone(&asks);
    let made = slot::<(Signal<Option<ElementId>>, ElementId)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 0.0, 400.0, 200.0));
            cx.on_reveal(viewport, move |_, _| a.set(a.get() + 1));
            let cover = cx.element();
            cx.bind_layout(cover, || placed(0.0, 0.0, 400.0, 800.0));
            cx.set_covers_window(cover, true);
            let text = text_input_at(cx, signal(500.0), signal(0.0));
            cx.set_children(cover, &[text]);
            cx.set_children(viewport, &[cover]);
            m.set(Some((cx.env().focus, text)));
            viewport
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let (focus, field) = take(&made);
    app.update(|| focus.set(Some(field)));
    for frame in 1..4 {
        app.frame(frame * FRAME_NS);
    }
    assert_eq!(asks.get(), 0);
}
