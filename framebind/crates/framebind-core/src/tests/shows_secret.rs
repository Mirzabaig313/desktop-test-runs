//! `App::shows_secret`: whether the last frame painted a secret, on pages with no glass.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{INK, PAGE, filled, painter, placed};
use crate::{
    App, BuildCx, Capitalize, EditBuffer, EditColors, ElementId, EnterAction, InputConfig,
    InputKind, Signal, TextInputConfig, TextStyle, Visual, signal,
};

const FRAME_NS: i64 = 16_666_667;

type Part = fn(&mut BuildCx) -> ElementId;

/// A 400 x 800 dp window that clips at its edge and holds `part` for as long as `on`, at `top` dp.
fn page(part: Part) -> (App, Signal<bool>, Signal<f32>) {
    let mut signals = None;
    let mut app = App::new(painter(), || {
        let (on, top) = (signal(true), signal(20.0));
        signals = Some((on, top));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || Visual {
                clip: true,
                ..filled(PAGE)
            });
            cx.bind_children(root, move |cx| {
                if !on.get() {
                    return Vec::new();
                }
                let holder = cx.element();
                cx.bind_layout(holder, move || placed(20.0, top.get(), 200.0, 40.0));
                let part = part(cx);
                cx.set_children(holder, &[part]);
                vec![holder]
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let (on, top) = signals.expect("set while building");
    (app, on, top)
}

fn text(cx: &mut BuildCx, sensitive: bool) -> ElementId {
    let style = move || (TextStyle::new(16.0).with_sensitive(sensitive), INK);
    let e = cx.text(|| "kumquat".to_owned(), style);
    cx.bind_layout(e, || placed(0.0, 0.0, 200.0, 40.0));
    e
}

fn plain(cx: &mut BuildCx) -> ElementId {
    text(cx, false)
}

fn sensitive(cx: &mut BuildCx) -> ElementId {
    text(cx, true)
}

fn marked(cx: &mut BuildCx) -> ElementId {
    let e = text(cx, false);
    cx.mark_secret(e);
    e
}

fn field(cx: &mut BuildCx, kind: InputKind) -> ElementId {
    let buffer = signal(EditBuffer::new("kumquat"));
    let field = cx.element();
    cx.bind_layout(field, || placed(0.0, 0.0, 200.0, 40.0));
    let editor = cx.text(String::new, || (TextStyle::new(16.0), INK));
    let masked = move || kind == InputKind::Secret { revealed: false };
    let colors = || EditColors::new(INK, INK, INK);
    let editable = cx.editable(editor, buffer, masked, || false, colors);
    cx.set_children(field, &[editor]);
    let config = move || InputConfig::new(kind, EnterAction::Done, false, Capitalize::None);
    cx.text_input(field, TextInputConfig::new(editable, buffer, config));
    field
}

#[test]
fn what_counts_is_a_secret_the_frame_painted() {
    let revealed: Part = |cx| field(cx, InputKind::Secret { revealed: true });
    let masked: Part = |cx| field(cx, InputKind::Secret { revealed: false });
    let name: Part = |cx| field(cx, InputKind::Text);
    for (what, part, secret) in [
        ("sensitive text", sensitive as Part, true),
        ("a marked element", marked, true),
        ("a revealed field", revealed, true),
        ("a masked field", masked, true),
        ("plain text", plain, false),
        ("a plain field", name, false),
    ] {
        let (mut app, ..) = page(part);
        assert!(!app.shows_secret(), "{what}: nothing is painted so far");
        app.frame(0).expect("the first frame");
        assert_eq!(app.shows_secret(), secret, "{what}");
    }
}

/// The answer is of the frames: a change is in it once it is drawn, as the screen shows it then, and a
/// page at rest keeps it with no frame.
#[test]
fn it_changes_with_the_frame() {
    let (mut app, on, top) = page(sensitive);
    app.frame(0).expect("the first frame");
    app.update(|| on.set(false));
    assert!(app.shows_secret(), "still on the screen");
    app.frame(FRAME_NS).expect("without it");
    assert!(!app.shows_secret());
    assert!(app.frame(2 * FRAME_NS).is_none(), "at rest");
    app.update(|| on.set(true));
    assert!(!app.shows_secret(), "not drawn so far");
    app.frame(3 * FRAME_NS).expect("with it");
    assert!(app.shows_secret());
    app.update(|| top.set(900.0));
    app.frame(4 * FRAME_NS).expect("outside its clip");
    assert!(!app.shows_secret());
}

/// The move to the background wipes after its last frame, and the screen still shows that frame.
#[test]
fn a_wipe_keeps_the_answer() {
    let (mut app, ..) = page(sensitive);
    app.frame(0).expect("the first frame");
    app.wipe_sensitive();
    assert!(app.shows_secret());
}

/// A paint that panics gives no frame: the one before it stays on the screen, and so does its answer.
#[test]
fn a_panic_in_the_paint_keeps_the_answer() {
    let mut kept = None;
    let mut app = App::new(painter(), || {
        let fail = signal(false);
        kept = Some(fail);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let canvas = cx.canvas(placed(0.0, 0.0, 40.0, 40.0), move |_| {
                assert!(!fail.get(), "the canvas fails");
            });
            // Painted after the canvas, so a paint cut short has not met it.
            let secret = sensitive(cx);
            cx.set_children(root, &[canvas, secret]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    assert!(app.shows_secret());
    let fail = kept.expect("set while building");
    app.update(|| fail.set(true));
    let failed = catch_unwind(AssertUnwindSafe(|| app.frame(FRAME_NS).is_some()));
    assert!(failed.is_err());
    assert!(app.shows_secret());
}

/// A canvas that draws a code in a sensitive style, which nothing marks.
fn canvas(cx: &mut BuildCx) -> ElementId {
    cx.canvas(placed(0.0, 0.0, 200.0, 40.0), |p| {
        let style = TextStyle::new(16.0).with_sensitive(true);
        p.text("kumquat", (0.0, 0.0), &style, INK);
    })
}

/// A field that masks itself in a capture: its bullets show.
fn self_masking(cx: &mut BuildCx) -> ElementId {
    let field = field(cx, InputKind::Secret { revealed: false });
    cx.mark_self_masking(field);
    field
}

/// A plain shape in place of a secret is no secret on the screen, once the frame with it is handed over:
/// the one before it still counts. A field's bullets count as they do without a capture.
#[test]
fn a_secret_hidden_in_a_capture_is_gone_with_its_frame() {
    for (what, part, hidden) in [
        ("sensitive text", sensitive as Part, true),
        ("a marked element", marked, true),
        ("a canvas", canvas, true),
        ("a field's bullets", self_masking, false),
    ] {
        let (mut app, ..) = page(part);
        app.frame(0).expect("the first frame");
        assert!(app.shows_secret(), "{what}");
        app.set_secrets_hidden(true);
        assert!(app.shows_secret(), "{what}: still on the screen");
        app.frame(FRAME_NS).expect("the masked frame");
        assert_eq!(app.shows_secret(), !hidden, "{what}");
        app.set_secrets_hidden(false);
        app.frame(2 * FRAME_NS).expect("the capture is over");
        assert!(app.shows_secret(), "{what}: back");
    }
}
