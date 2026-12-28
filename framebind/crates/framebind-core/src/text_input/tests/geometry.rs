//! `App::ime_rect` and `App::ime_offset_at`, in physical window px. A secret field gives `[0, y, 0,
//! height]` and the end of its selection, whatever its text.

use std::cell::Cell;
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{Field, INK, LEFT, Log, PAD, SCALE, TOP_A, config, field, fields, painter, style};
use crate::editable::CARET_WIDTH_DP;
use crate::{
    Align, App, BuildCx, Dimension, Direction, Edges, EditColors, EditGeometry, ElementId, ImeText,
    InputKind, LayoutStyle, Offsets, PlatformRequest, Position, Signal, TextInputConfig, Transform,
    Visual, signal,
};

type FocusSignal = Signal<Option<ElementId>>;

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const REVEALED: InputKind = InputKind::Secret { revealed: true };

/// The answer of a secret in field a, which is 300 × 100 dp at `LEFT`, `TOP_A`.
const SECRET_PX: [f32; 4] = [0.0, TOP_A * SCALE, 0.0, 100.0 * SCALE];

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn assert_rect(got: Option<[f32; 4]>, want: [f32; 4]) {
    let got = got.expect("a rect");
    assert!(
        got.iter().zip(want).all(|(&g, w)| near(g, w)),
        "{got:?} against {want:?}"
    );
}

fn painted(app: &mut App, field: Field) -> EditGeometry {
    let geometry = field.editable.geometry();
    app.update(move || geometry.get_untracked())
}

/// The painted caret's box in window px, by the origin and zoom of the geometry.
fn caret_px(g: &EditGeometry) -> [f32; 4] {
    let [x, y, w, h] = g.caret;
    let (ox, oy) = g.window_origin;
    [
        (ox + g.zoom * x) * SCALE,
        (oy + g.zoom * y) * SCALE,
        g.zoom * w * SCALE,
        g.zoom * h * SCALE,
    ]
}

/// Field a in a holder drawn at `zoom`, in a window of 400 × 800 dp. Not painted yet.
fn built(zoom: f32, buffer: EditBuffer, kind: InputKind) -> (App, Field, FocusSignal) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let log: Log = Rc::default();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let holder = cx.element();
            cx.bind_transform(holder, move || Transform::scale_about(zoom, (0.0, 0.0)));
            let a = field(cx, buffer, kind, TOP_A, "a", &log);
            out.set(Some((a, cx.env().focus)));
            cx.set_children(holder, &[a.id]);
            cx.set_children(root, &[holder]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let (a, focus) = made.get().expect("built");
    (app, a, focus)
}

/// `built`, focused and painted.
fn focused(zoom: f32, buffer: EditBuffer, kind: InputKind) -> (App, Field) {
    let (mut app, a, focus) = built(zoom, buffer, kind);
    start_keyboard(&mut app, a, focus);
    app.frame(0).expect("first frame");
    (app, a)
}

fn start_keyboard(app: &mut App, a: Field, focus: FocusSignal) {
    let id = a.id;
    app.update(move || focus.set(Some(id)));
    assert!(matches!(
        app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
}

#[test]
fn the_caret_rect_is_in_window_px() {
    let mut f = fields(EditBuffer::new("hello"), InputKind::Text);
    f.focus_a();
    let g = painted(&mut f.app, f.a);
    assert_rect(f.app.ime_rect(5, 5), caret_px(&g));
    // The corner of the content box, as wide as the caret and one line tall, at scale 2.
    let line_px = g.line_height * SCALE;
    assert_rect(
        f.app.ime_rect(0, 0),
        [
            (LEFT + PAD) * SCALE,
            (TOP_A + PAD) * SCALE,
            CARET_WIDTH_DP * SCALE,
            line_px,
        ],
    );
}

#[test]
fn a_range_rect_covers_its_first_line() {
    let mut f = fields(EditBuffer::new("ab\ncd"), InputKind::Text);
    f.focus_a();
    let start = f.app.ime_rect(1, 1).expect("caret rect");
    let line_end = f.app.ime_rect(2, 2).expect("caret rect");
    // "b\nc" goes on in the second line, so its box ends with the first.
    let run = f.app.ime_rect(1, 4).expect("range rect");
    assert!(near(run[0], start[0]), "starts at the b");
    assert!(near(run[0] + run[2], line_end[0]), "ends at the line's end");
    assert!(
        near(run[1], start[1]) && near(run[3], start[3]),
        "one line tall"
    );
    assert!(run[2] > 0.0);
    let second = f.app.ime_rect(3, 5).expect("second line");
    assert!(
        near(second[1], start[1] + start[3]),
        "{second:?} under {start:?}"
    );
}

#[test]
fn a_scaled_field_scales_its_rect() {
    let (mut app, a) = focused(2.0, EditBuffer::new("hello"), InputKind::Text);
    let g = painted(&mut app, a);
    assert!(
        near(g.zoom, 2.0),
        "the holder draws the field twice as large"
    );
    assert_rect(app.ime_rect(5, 5), caret_px(&g));
    // Twice as far out and twice as large as in the unscaled field.
    let (plain, _) = focused(1.0, EditBuffer::new("hello"), InputKind::Text);
    let one = plain.ime_rect(0, 0).expect("unscaled rect");
    let two = app.ime_rect(0, 0).expect("scaled rect");
    assert_rect(
        Some(two),
        [one[0] * 2.0, one[1] * 2.0, one[2] * 2.0, one[3] * 2.0],
    );
}

#[test]
fn offset_at_finds_the_nearest_stop() {
    let mut f = fields(EditBuffer::new("a\u{1F44D}b"), InputKind::Text);
    f.focus_a();
    // In UTF-16 units the thumb is two, so the stops are 0, 1, 3 and 4.
    for stop in [0, 1, 3, 4] {
        let [x, y, _, h] = f.app.ime_rect(stop, stop).expect("rect");
        assert_eq!(
            f.app.ime_offset_at(x + 1.0, y + h / 2.0),
            Some(stop),
            "{stop}"
        );
    }
    let [_, y, _, h] = f.app.ime_rect(0, 0).expect("rect");
    assert_eq!(f.app.ime_offset_at(0.0, y + h / 2.0), Some(0));
    assert_eq!(f.app.ime_offset_at(1.0e6, y + h / 2.0), Some(4));
    assert_eq!(f.app.ime_offset_at(1.0e6, 0.0), Some(4));
    assert_eq!(f.app.ime_offset_at(1.0e6, 1.0e6), Some(4));
}

#[test]
fn offset_at_picks_the_line_under_the_point() {
    let mut f = fields(EditBuffer::new("ab\ncd"), InputKind::Text);
    f.focus_a();
    let [x, y, _, h] = f.app.ime_rect(3, 3).expect("second line start");
    assert_eq!(f.app.ime_offset_at(x + 1.0, y + h / 2.0), Some(3));
    let [x, y, _, h] = f.app.ime_rect(2, 2).expect("first line end");
    assert_eq!(f.app.ime_offset_at(x + 1.0, y + h / 2.0), Some(2));
}

#[test]
fn offset_at_follows_a_scaled_field() {
    let (app, _) = focused(2.0, EditBuffer::new("hello"), InputKind::Text);
    for stop in [0, 2, 5] {
        let [x, y, _, h] = app.ime_rect(stop, stop).expect("rect");
        assert_eq!(
            app.ime_offset_at(x + 1.0, y + h / 2.0),
            Some(stop),
            "{stop}"
        );
    }
}

#[test]
fn offset_at_refuses_non_finite_points() {
    let mut f = fields(EditBuffer::new("hello"), InputKind::Text);
    f.focus_a();
    for (x, y) in [
        (f32::NAN, 100.0),
        (100.0, f32::NAN),
        (f32::INFINITY, 100.0),
        (100.0, f32::NEG_INFINITY),
    ] {
        assert_eq!(f.app.ime_offset_at(x, y), None);
    }
    assert!(f.app.ime_offset_at(100.0, 100.0).is_some());
}

#[test]
fn a_reversed_range_has_no_rect() {
    let mut f = fields(EditBuffer::new("hello"), InputKind::Text);
    f.focus_a();
    assert_eq!(f.app.ime_rect(3, 1), None);
    assert!(f.app.ime_rect(1, 3).is_some());
    assert_eq!(f.app.ime_rect(2, 500), f.app.ime_rect(2, 5));
    assert_eq!(f.app.ime_rect(500, 900), f.app.ime_rect(5, 5));
}

#[test]
fn queries_without_a_field_are_none() {
    let f = fields(EditBuffer::new("hello"), InputKind::Text);
    assert_eq!(f.app.ime_rect(0, 1), None);
    assert_eq!(f.app.ime_offset_at(100.0, 100.0), None);
}

#[test]
fn queries_before_the_first_paint_are_none() {
    // Otherwise the answer would tell whether the text was drawn.
    for kind in [InputKind::Text, REVEALED] {
        let (mut app, a, focus) = built(1.0, EditBuffer::new("hello"), kind);
        start_keyboard(&mut app, a, focus);
        assert_eq!(app.ime_rect(0, 1), None, "{kind:?}");
        assert_eq!(app.ime_offset_at(100.0, 100.0), None, "{kind:?}");
        app.frame(0).expect("first frame");
        assert!(app.ime_rect(0, 1).is_some(), "{kind:?}");
        assert!(app.ime_offset_at(100.0, 100.0).is_some(), "{kind:?}");
    }
}

#[test]
fn a_secret_rect_ignores_the_text() {
    // Secrets with wide and narrow glyphs, of the same and of other lengths.
    let wide = "WWWWWWW";
    let narrow = "iiiiiii";
    let texts = ["hunter2", wide, narrow, "x", "WWWWWWWWWWWWWWWWWWWW", ""];
    for text in texts {
        for kind in [REVEALED, HIDDEN] {
            let (app, _) = focused(1.0, EditBuffer::new(text), kind);
            for (start, end) in [(0, 0), (0, 3), (2, 5), (0, 100), (5, 5), (100, 100)] {
                assert_rect(app.ime_rect(start, end), SECRET_PX);
            }
            // The caret is at the end, so this is the length that `ime_text` gives in bullets.
            let units = text.encode_utf16().count();
            for (x, y) in [(0.0, 0.0), (80.0, 80.0), (400.0, 150.0), (1.0e6, 1.0e6)] {
                assert_eq!(app.ime_offset_at(x, y), Some(units), "{text:?} at {x} {y}");
            }
        }
    }
}

#[test]
fn a_secret_offset_is_its_selections_end() {
    let (mut app, a) = focused(1.0, EditBuffer::new("hunter2"), REVEALED);
    let buffer = a.buffer;
    app.update(move || buffer.update(|b| b.set_selection_utf16(1, 3)));
    assert_eq!(app.ime_offset_at(10.0, 10.0), Some(3));
    assert_eq!(app.ime_offset_at(500.0, 90.0), Some(3));
    app.update(move || buffer.update(|b| b.set_selection_utf16(5, 2)));
    assert_eq!(
        app.ime_offset_at(10.0, 10.0),
        Some(5),
        "the end, not the focus"
    );
}

#[test]
fn a_plain_kind_secret_buffer_is_boxed() {
    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let (app, _) = focused(1.0, secret, InputKind::Text);
    assert_rect(app.ime_rect(0, 4), SECRET_PX);
    assert_eq!(app.ime_offset_at(90.0, 90.0), Some(7));
}

#[test]
fn a_secret_rect_scales_with_the_field() {
    let (app, _) = focused(2.0, EditBuffer::new("hunter2"), HIDDEN);
    let r = app.ime_rect(0, 2).expect("box");
    assert_rect(
        Some(r),
        [
            2.0 * SECRET_PX[0],
            2.0 * SECRET_PX[1],
            2.0 * SECRET_PX[2],
            2.0 * SECRET_PX[3],
        ],
    );
}

#[test]
fn a_secret_field_not_started_answers_nothing() {
    let (mut app, _, _) = built(1.0, EditBuffer::new("hunter2"), HIDDEN);
    app.frame(0).expect("first frame");
    assert_eq!(app.ime_rect(0, 1), None);
    assert_eq!(app.ime_offset_at(10.0, 10.0), None);
}

#[test]
fn queries_want_no_frame() {
    let mut f = fields(EditBuffer::new("hello"), InputKind::Text);
    f.focus_a();
    let mut now = 0;
    // Draws the frames that the focus asks for.
    while f.app.frame(now).is_some() {
        now += 16_666_667;
        assert!(now < 2_000_000_000, "the field never settles");
    }
    assert_eq!(f.app.next_deadline_ns(), None);
    for _ in 0..3 {
        f.app.ime_rect(0, 2);
        f.app.ime_offset_at(100.0, 100.0);
        f.app.ime_text(ImeText::Range { start: 0, end: 3 });
    }
    assert!(
        f.app.frame(now + 16_666_667).is_none(),
        "a query asked for a frame"
    );
    assert_eq!(f.app.next_deadline_ns(), None);
}

/// A text input with a text child that is the editable and as wide as its text, as in the fields of
/// `framebind-widgets`.
struct Nested {
    root: LayoutStyle,
    field: LayoutStyle,
    inner: LayoutStyle,
    clip: bool,
    kind: InputKind,
}

/// 300 × 100 dp at (`LEFT`, `TOP_A`).
fn fixed_field() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(LEFT),
            top: Some(TOP_A),
            ..Offsets::default()
        },
        width: Dimension::Dp(300.0),
        height: Dimension::Dp(100.0),
        align_items: Align::Start,
        ..LayoutStyle::default()
    }
}

/// As wide as its text and its padding, and at least 48 dp tall.
fn flexible_field() -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        padding: Edges::all(8.0),
        min_height: Dimension::Dp(48.0),
        ..LayoutStyle::default()
    }
}

/// A 400 × 800 dp row, in which a child is as wide as its content.
fn row_root() -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(800.0),
        ..LayoutStyle::default()
    }
}

/// A 400 × 800 dp column that centres its child.
fn centred_root() -> LayoutStyle {
    LayoutStyle {
        align_items: Align::Center,
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(800.0),
        ..LayoutStyle::default()
    }
}

fn nested(text: &str, n: Nested) -> (App, ElementId, FocusSignal) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let text = text.to_owned();
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new(&text));
        let Nested {
            root: root_style,
            field: field_style,
            inner: inner_style,
            clip,
            kind,
        } = n;
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, move || root_style);
            let outer = cx.element();
            cx.bind_layout(outer, move || field_style);
            if clip {
                cx.bind_visual(outer, || Visual::default().clip(true));
            }
            let inner = cx.text(String::new, style);
            cx.bind_layout(inner, move || inner_style);
            let editable = cx.editable(
                inner,
                buffer,
                move || matches!(kind, InputKind::Secret { revealed: false }),
                || true,
                || EditColors::new(INK, INK, INK),
            );
            cx.set_children(outer, &[inner]);
            cx.text_input(
                outer,
                TextInputConfig::new(editable, buffer, move || config(kind)),
            );
            out.set(Some((outer, cx.env().focus)));
            cx.set_children(root, &[outer]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let (outer, focus) = made.get().expect("built");
    app.update(move || focus.set(Some(outer)));
    assert!(matches!(
        app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    app.frame(0).expect("first frame");
    (app, outer, focus)
}

fn fixed(kind: InputKind) -> Nested {
    Nested {
        root: LayoutStyle::default(),
        field: fixed_field(),
        inner: LayoutStyle::default(),
        clip: false,
        kind,
    }
}

#[test]
fn a_secret_rect_has_no_width() {
    // The box of the text element would give away the length of a password.
    for text in ["i", "iiiiiii", "WWWWWWWWWWWWWWWWWWWWWWWW", ""] {
        let (app, _, _) = nested(text, fixed(REVEALED));
        for (start, end) in [(0, 0), (0, 1), (0, 100)] {
            assert_rect(app.ime_rect(start, end), SECRET_PX);
        }
    }
}

/// Checks that `ime_rect` gives the same answer for secrets of different glyphs and lengths, while
/// the width of the field does differ.
fn assert_text_free(root: fn() -> LayoutStyle) {
    for kind in [REVEALED, HIDDEN] {
        let mut answers = Vec::new();
        let mut widths = Vec::new();
        for text in ["", "i", "iiii", "WWWW", "WWWWWWWWWWWWWWWWWWWW"] {
            let n = Nested {
                root: root(),
                field: flexible_field(),
                inner: LayoutStyle::default(),
                clip: false,
                kind,
            };
            let (app, field, _) = nested(text, n);
            widths.push(app.layout_of(field).expect("laid out").w);
            answers.push([(0, 0), (0, 2), (0, 100)].map(|(s, e)| app.ime_rect(s, e)));
        }
        assert!(
            widths.windows(2).any(|w| !near(w[0], w[1])),
            "{kind:?}: the field's width does not follow its text: {widths:?}"
        );
        assert!(
            answers.iter().all(|a| *a == answers[0]),
            "{kind:?}: {answers:?}"
        );
        let [x, _, w, h] = answers[0][0].expect("a rect");
        assert!(x == 0.0 && w == 0.0 && h >= 48.0 * SCALE, "{x} {w} {h}");
    }
}

#[test]
fn a_secret_rect_is_text_free_in_a_row() {
    assert_text_free(row_root);
}

#[test]
fn a_secret_rect_is_text_free_when_centred() {
    assert_text_free(centred_root);
}

#[test]
fn a_secret_offset_needs_only_the_fields_paint() {
    // The text element lies outside the field's clip and is culled.
    let mut field = fixed_field();
    field.width = Dimension::Dp(20.0);
    let n = Nested {
        root: LayoutStyle::default(),
        field,
        inner: LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                start: Some(100.0),
                ..Offsets::default()
            },
            ..LayoutStyle::default()
        },
        clip: true,
        kind: REVEALED,
    };
    let (app, _, _) = nested("hunter2", n);
    assert_eq!(app.ime_offset_at(10.0, 10.0), Some(7));
    assert_rect(app.ime_rect(0, 3), SECRET_PX);
}

#[test]
fn a_culled_field_answers_nothing() {
    // The clip shrinks to 50 × 20 dp, so the field is culled and its last layout is stale.
    for kind in [InputKind::Text, REVEALED] {
        let made = Rc::new(Cell::new(None));
        let out = Rc::clone(&made);
        let log: Log = Rc::default();
        let mut app = App::new(painter(), move || {
            let height = signal(300.0_f32);
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let holder = cx.element();
                cx.bind_layout(holder, move || LayoutStyle {
                    width: Dimension::Dp(400.0),
                    height: Dimension::Dp(height.get()),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(holder, || Visual::default().clip(true));
                let a = field(cx, EditBuffer::new("hello"), kind, TOP_A, "a", &log);
                out.set(Some((a, cx.env().focus, height)));
                cx.set_children(holder, &[a.id]);
                cx.set_children(root, &[holder]);
                root
            }
        });
        app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
        let (a, focus, height) = made.get().expect("built");
        start_keyboard(&mut app, a, focus);
        app.frame(0).expect("first frame");
        assert!(app.ime_rect(0, 1).is_some(), "{kind:?} shown");
        assert!(app.ime_offset_at(100.0, 100.0).is_some(), "{kind:?} shown");
        app.update(move || height.set(20.0));
        app.frame(16_000_000).expect("a frame for the new layout");
        assert_eq!(app.ime_rect(0, 1), None, "{kind:?}");
        assert_eq!(app.ime_offset_at(100.0, 100.0), None, "{kind:?}");
    }
}
