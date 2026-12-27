use framebind_core::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Capitalize, Dimension, Edges, EditBuffer, ElementId, EnterAction, ImeEdit,
    ImeText, InputKind, Key, KeyEvent, LayoutStyle, MenuAction, Modifiers, PlatformRequest,
    PointerEvent, PointerPhase, Rgba, Signal, TextStyle, View, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::{GlyphInstance, QuadInstance};
use framebind_render::scene::Batch;

use super::{Slot, frame_of, painter, probe};
use crate::{
    ColorRole, TextField, column, default_theme, scroll_view, search_field, secret_field,
    text_field, theme_override,
};

const SCALE: f32 = 2.0;
const MS: i64 = 1_000_000;
/// One body line: 16 dp on a 24 dp line.
const LINE: f32 = 24.0;
/// The field's padding: `SPACE.l` at the sides, and above and below what centres one line in
/// Soft's 44 dp control height.
const PAD_X: f32 = 16.0;
const PAD_Y: f32 = 10.0;
const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

type Built = Rc<RefCell<Option<(Signal<EditBuffer>, Signal<Option<ElementId>>)>>>;

/// An app with one field in its root column, and what the tests drive it with.
struct Harness {
    app: App,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    /// The field's box.
    field: Slot,
    /// The time of the last event or frame, in ms.
    now: i64,
}

/// An app `width` × 800 dp at scale 2 whose root column holds `make(buffer)`, for a buffer
/// that starts as `initial`. Painted once at time 0.
fn harness<V: View + 'static>(
    width: f32,
    initial: EditBuffer,
    make: impl FnOnce(Signal<EditBuffer>) -> V + 'static,
) -> Harness {
    let field = Slot::default();
    let built: Built = Rc::default();
    let (f, b) = (field.clone(), built.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(initial);
            *b.borrow_mut() = Some((buffer, cx.env().focus));
            column((probe(make(buffer), &f),)).build(cx)
        }
    });
    app.set_viewport((width * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (buffer, focus) = built.borrow().expect("built");
    Harness {
        app,
        buffer,
        focus,
        field,
        now: 0,
    }
}

impl Harness {
    /// A tap at (`x`, `y`) dp, `after_ms` after the last event, lasting 40 ms, then a frame.
    fn tap(&mut self, x: f32, y: f32, after_ms: i64) {
        let down = self.now + after_ms;
        let (px, py) = (x * SCALE, y * SCALE);
        self.app.pointer(PointerEvent::touch(
            PointerPhase::Down,
            0,
            px,
            py,
            down * MS,
        ));
        self.app.pointer(PointerEvent::touch(
            PointerPhase::Up,
            0,
            px,
            py,
            (down + 40) * MS,
        ));
        self.now = down + 40;
        self.frames(1);
    }

    /// `n` frames, 16 ms apart.
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += 16;
            self.app.frame(self.now * MS);
        }
    }

    fn selection(&mut self) -> std::ops::Range<usize> {
        let b = self.buffer;
        self.app.update(move || b.with(EditBuffer::selection))
    }

    fn text(&mut self) -> String {
        let b = self.buffer;
        self.app.update(move || b.with(|b| b.text().to_owned()))
    }

    fn focused(&mut self) -> Option<ElementId> {
        let f = self.focus;
        self.app.update(move || f.get_untracked())
    }

    fn commit(&mut self, text: &str) {
        assert!(self.app.ime_edit(ImeEdit::Commit {
            text: text.to_owned(),
            cursor: 1,
        }));
    }

    /// The caret quads of a frame drawn `dt_ms` after the last one; `None` when nothing
    /// was drawn. Also whether another frame is wanted.
    fn caret_frame(&mut self, dt_ms: i64) -> Option<(Vec<[f32; 4]>, bool)> {
        self.now += dt_ms;
        let frame = self.app.frame(self.now * MS)?;
        Some((
            carets(&testing::instances(&frame.scene).quads),
            frame.wants_next,
        ))
    }

    /// Draws until no frame wants another.
    fn settle(&mut self) {
        while self.caret_frame(1).is_some_and(|(_, next)| next) {}
    }

    /// How many frames are drawn over the next `ms`, asked for every 16 ms.
    fn drawn_over(&mut self, ms: i64) -> usize {
        let steps = 0..ms / 16;
        steps.filter(|_| self.caret_frame(16).is_some()).count()
    }

    /// Draws frames until the caret shows (it may be in its off half), at most 2 s.
    fn shown_caret(&mut self) -> [f32; 4] {
        for _ in 0..125 {
            if let Some((c, _)) = self.caret_frame(16)
                && let Some(&c) = c.first()
            {
                return c;
            }
        }
        panic!("the caret never showed");
    }
}

/// The caret quads (2 dp wide, in the primary colour), in dp: x, y, w, h.
fn carets(quads: &[QuadInstance]) -> Vec<[f32; 4]> {
    let primary = to_linear_premul(default_theme(false).colors.primary);
    quads
        .iter()
        .filter(|q| q.fill == primary && (q.bounds[2] - 2.0 * SCALE).abs() < 0.01)
        .map(|q| q.bounds.map(|v| v / SCALE))
        .collect()
}

fn glyphs_in(glyphs: &[GlyphInstance], c: Rgba) -> Vec<GlyphInstance> {
    glyphs
        .iter()
        .filter(|g| g.color == to_linear_premul(c))
        .copied()
        .collect()
}

/// The x (dp, from the text's start) of the caret before `byte` of `text` in body type.
fn caret_x(text: &str, byte: usize) -> f32 {
    let style = TextStyle::new(16.0 * SCALE)
        .with_line_height(1.3)
        .with_editable(true);
    painter().layout(text, &style, None).caret(byte).x / SCALE
}

/// The kinds the keyboard was (re)started with.
fn started(requests: &[PlatformRequest]) -> Vec<InputKind> {
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { config, .. } => Some(config.kind),
            _ => None,
        })
        .collect()
}

// ---- touch and the caret ----

#[test]
fn tap_focuses_and_places_caret() {
    let mut h = harness(400.0, EditBuffer::new("hello world"), text_field);
    assert_eq!(h.focused(), None);
    // Just right of the boundary before "world".
    let x = PAD_X + caret_x("hello world", 6) + 1.0;
    h.tap(x, 24.0, 100);
    assert_eq!(h.focused(), h.field.get(), "the field takes the focus");
    assert_eq!(started(&h.app.take_requests()), [InputKind::Text]);
    assert_eq!(h.selection(), 6..6);

    // A second tap on the focused field (a second later: no double tap) moves the caret
    // and asks for the keyboard again, which the user may have closed with Back.
    h.tap(PAD_X + caret_x("hello world", 11) + 4.0, 24.0, 1_000);
    assert_eq!(h.selection(), 11..11);
    let requests = h.app.take_requests();
    assert!(
        requests.contains(&PlatformRequest::ShowKeyboard),
        "{requests:?}"
    );
    assert_eq!(started(&requests), [], "no restart: {requests:?}");
}

#[test]
fn double_tap_selects_word() {
    let mut h = harness(400.0, EditBuffer::new("hello world"), text_field);
    let x = PAD_X + caret_x("hello world", 8);
    h.tap(x, 24.0, 100);
    assert_eq!(h.selection(), 8..8);
    h.tap(x, 24.0, 100);
    assert_eq!(h.selection(), 6..11, "the word under the second tap");
    for _ in 0..70 {
        let (shown, _) = h.caret_frame(16).unwrap_or_default();
        assert_eq!(
            shown,
            Vec::<[f32; 4]>::new(),
            "no caret while a selection shows"
        );
    }
}

#[test]
fn caret_blinks_on_a_timer_without_continuous_frames() {
    let mut h = harness(400.0, EditBuffer::new("hi"), text_field);
    let (shown, _) = h.caret_frame(16).unwrap_or_default();
    assert_eq!(shown.len(), 0, "no caret before focus");
    // Down at 116 ms, Up at 156 ms: the blink counts from the Up.
    h.tap(40.0, 24.0, 100);
    let up = h.now - 16;
    assert_eq!(h.focused(), h.field.get());
    // Settle whatever the tap set going (the geometry of the new caret).
    while h.caret_frame(0).is_some_and(|(_, next)| next) {}
    let (shown, wants_next) = h.caret_frame(1).unwrap_or_default();
    assert!(shown.len() <= 1);
    assert!(!wants_next, "no continuous frames for a blink");
    assert_eq!(h.app.next_deadline_ns(), Some((up + 500) * MS));

    h.now = up + 500;
    let (shown, wants_next) = h.caret_frame(0).expect("the blink repaints");
    assert_eq!(shown.len(), 0, "off after 500 ms");
    assert!(!wants_next);
    assert_eq!(h.app.next_deadline_ns(), Some((up + 1_000) * MS));
    h.now = up + 1_000;
    assert_eq!(h.caret_frame(0).expect("frame").0.len(), 1, "on again");
    h.now = up + 1_500;
    assert_eq!(h.caret_frame(0).expect("frame").0.len(), 0, "off");

    // An edit while it is off makes it solid at once, and the 500 ms start again.
    h.commit("!");
    assert_eq!(h.caret_frame(20).expect("frame").0.len(), 1, "solid");
    let edited = h.now;
    while h.caret_frame(0).is_some_and(|(_, next)| next) {}
    assert_eq!(h.app.next_deadline_ns(), Some((edited + 500) * MS));

    // Without the focus there is no caret and no timer.
    let focus = h.focus;
    h.app.update(move || focus.set(None));
    assert_eq!(h.caret_frame(20).expect("frame").0.len(), 0);
    assert_eq!(h.app.next_deadline_ns(), None);
}

/// The two ways a window loses the keyboard: another one is in front, or a sheet or a panel is over
/// it.
const LEAVE: [fn(&mut App, bool); 2] = [App::set_window_active, App::set_window_focused];

#[test]
fn a_window_without_the_keyboard_hides_the_caret_and_rests() {
    for leave in LEAVE {
        hides_the_caret_and_rests(leave);
    }
}

fn hides_the_caret_and_rests(leave: fn(&mut App, bool)) {
    let mut h = harness(400.0, EditBuffer::new("hi"), text_field);
    h.tap(40.0, 24.0, 100);
    h.settle();
    // Left in each half of the blink.
    for wait in [0, 500] {
        assert!(h.drawn_over(5_000) >= 8, "it blinks while active");
        h.shown_caret();
        h.caret_frame(wait);
        leave(&mut h.app, false);
        h.settle();
        assert_eq!(h.drawn_over(5_000), 0, "no frame at rest, left at {wait}");
        assert_eq!(h.app.next_deadline_ns(), None, "and no timer");
        assert_eq!(pushed_caret(&mut h, 1).1[0].1, [0.0; 4], "hidden");
        // An edit from the app's side shows no caret either.
        h.commit("!");
        h.settle();
        assert_eq!(h.drawn_over(5_000), 0, "nor after an edit");
        assert_eq!(pushed_caret(&mut h, 1).1[0].1, [0.0; 4], "still hidden");

        leave(&mut h.app, true);
        let shown = h.caret_frame(1).expect("drawn").0;
        assert_eq!(shown.len(), 1, "back at once");
    }
    assert!(h.drawn_over(5_000) >= 8, "and it blinks on");
}

/// The border of the field's box: its width in dp and its colour.
fn box_border(h: &mut Harness) -> (f32, [f32; 4]) {
    h.now += 16;
    h.app.repaint_all();
    let frame = h.app.frame(h.now * MS).expect("forced");
    let quads = testing::instances(&frame.scene).quads;
    let boxed = quads.iter().find(|q| q.border_width > 0.0);
    let boxed = boxed.expect("the box has a border");
    (boxed.border_width, boxed.border)
}

/// AppKit takes its focus ring off a field whose window lost the keyboard, and the field looks as one
/// at rest (measured on macOS 26.6).
#[test]
fn a_window_without_the_keyboard_draws_the_resting_border() {
    draws_the_resting_border(harness(400.0, EditBuffer::new("hi"), text_field));
    draws_the_resting_border(harness(400.0, EditBuffer::new("hi"), search_field));
}

fn draws_the_resting_border(mut h: Harness) {
    let rest = box_border(&mut h);
    h.tap(40.0, 24.0, 100);
    let focused = box_border(&mut h);
    assert_ne!(focused, rest);
    for leave in LEAVE {
        leave(&mut h.app, false);
        assert_eq!(box_border(&mut h), rest, "as a field at rest");
        leave(&mut h.app, true);
        assert_eq!(box_border(&mut h), focused, "back with the keyboard");
    }
}

/// The selection takes the look's accent fill, see-through, and its two handles take it as it is.
#[test]
fn a_selection_and_its_handles_take_the_accent_fill() {
    let mut h = harness(400.0, EditBuffer::new("hello"), |b| {
        theme_override(
            |_, theme| theme.with_controls(theme.controls.with_accent_fill(ColorRole::Danger)),
            text_field(b),
        )
    });
    h.tap(40.0, 24.0, 100);
    let buffer = h.buffer;
    h.app.update(move || buffer.update(|b| b.select(1, 4)));
    // The handles follow the text's geometry, which is a frame behind.
    h.frames(2);
    let frame = h.scene();
    let danger = default_theme(false).colors.danger;
    let Rgba(r, g, b, _) = danger;
    let chosen = to_linear_premul(Rgba(r, g, b, 0x55));
    let quads = testing::instances(&frame.scene).quads;
    let drawn = |fill| quads.iter().filter(|q| q.fill == fill).count();
    assert_eq!(drawn(chosen), 1, "the selection");
    assert_eq!(drawn(to_linear_premul(danger)), 2, "its handles");
    assert!(h.handles().is_empty(), "none in the accent");
}

#[test]
fn a_selection_stops_the_blink_and_its_end_shows_the_caret() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    // Not by a tap, whose caret handle goes after 4 s with a frame of its own.
    let (focus, field, buffer) = (h.focus, h.field.get(), h.buffer);
    let select = move |a, b| buffer.update(|buffer| buffer.select(a, b));
    h.app.update(move || focus.set(field));
    h.settle();
    // Selected in each half of the blink.
    for wait in [0, 500] {
        assert!(h.drawn_over(5_000) >= 8, "a caret blinks");
        h.shown_caret();
        h.caret_frame(wait);
        h.app.update(move || select(1, 4));
        h.settle();
        assert_eq!(h.drawn_over(5_000), 0, "no frame at rest, left at {wait}");
        assert_eq!(h.app.next_deadline_ns(), None, "and no timer");

        h.app.update(move || select(4, 4));
        let shown = h.caret_frame(1).expect("drawn").0;
        assert_eq!(shown.len(), 1, "a caret at once");
    }
    assert!(h.drawn_over(5_000) >= 8, "and it blinks on");

    // A selection that ends in an inactive window leaves no caret there.
    h.app.update(move || select(1, 4));
    h.app.set_window_active(false);
    h.app.update(move || select(4, 4));
    h.settle();
    assert_eq!(pushed_caret(&mut h, 1).1[0].1, [0.0; 4], "hidden");
    assert_eq!(h.app.next_deadline_ns(), None, "no timer");
}

#[test]
fn an_inactive_window_keeps_the_selection() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    // Not by a tap, whose caret handle goes after 4 s with a frame of its own.
    let (focus, field, buffer) = (h.focus, h.field.get(), h.buffer);
    h.app.update(move || focus.set(field));
    h.app.update(move || buffer.update(|b| b.select(1, 4)));
    h.settle();
    let Rgba(r, g, b, _) = default_theme(false).colors.primary;
    let fill = to_linear_premul(Rgba(r, g, b, 0x55));
    for active in [true, false] {
        h.app.set_window_active(active);
        h.app.repaint_all();
        h.now += 16;
        let frame = h.app.frame(h.now * MS).expect("forced");
        let quads = testing::instances(&frame.scene).quads;
        let selected = quads.iter().filter(|q| q.fill == fill).count();
        assert_eq!(selected, 1, "active {active}");
    }
    h.settle();
    assert_eq!(h.drawn_over(5_000), 0, "no frame at rest");
}

/// The index among the quads and the fill of the one 2 dp wide quad a focused field pushes for
/// its caret (shown, or transparent in the off half), with the batches of the frame it is in.
fn pushed_caret(h: &mut Harness, dt_ms: i64) -> (Vec<Batch>, Vec<(usize, [f32; 4])>) {
    h.now += dt_ms;
    // Forced, so an unfocused field at rest still draws.
    h.app.repaint_all();
    let frame = h.app.frame(h.now * MS).expect("a frame");
    let primary = to_linear_premul(default_theme(false).colors.primary);
    let found = testing::instances(&frame.scene)
        .quads
        .iter()
        .enumerate()
        .filter(|(_, q)| (q.bounds[2] - 2.0 * SCALE).abs() < 0.01)
        .filter(|(_, q)| q.fill == primary || q.fill == [0.0; 4])
        .map(|(i, q)| (i, q.fill))
        .collect();
    (frame.scene.batches(), found)
}

#[test]
fn a_blinking_caret_keeps_its_draw_position() {
    // The caret at the start, in the middle (over a glyph) and at the end of "hello".
    for at in [0, 2, 5] {
        let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
        let primary = to_linear_premul(default_theme(false).colors.primary);
        assert_eq!(pushed_caret(&mut h, 16).1, [], "no caret before focus");
        h.tap(40.0, 24.0, 100);
        let b = h.buffer;
        h.app.update(move || b.update(|b| b.set_caret(at)));
        while h.caret_frame(0).is_some_and(|(_, next)| next) {}
        let (shown_batches, shown) = pushed_caret(&mut h, 1);
        assert_eq!(shown.len(), 1, "one caret quad at {at}");
        assert_eq!(shown[0].1, primary);
        // Half a blink later it is off: the quad is still there, in the same place in the
        // draw order, with premultiplied alpha 0.
        let (hidden_batches, hidden) = pushed_caret(&mut h, 500);
        assert_eq!(hidden.len(), 1, "the off half pushes the quad at {at}");
        assert_eq!(hidden[0], (shown[0].0, [0.0; 4]), "at {at}");
        assert_eq!(hidden_batches, shown_batches, "the same batches at {at}");
        let (on_batches, on) = pushed_caret(&mut h, 500);
        assert_eq!((on_batches, on), (shown_batches, shown), "on again at {at}");
    }
}

#[test]
fn an_unfocused_field_pushes_no_caret() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    for _ in 0..3 {
        assert_eq!(pushed_caret(&mut h, 500).1, []);
    }
    // A field that lost the focus pushes none in either half.
    h.tap(40.0, 24.0, 100);
    assert_eq!(pushed_caret(&mut h, 1).1.len(), 1);
    let focus = h.focus;
    h.app.update(move || focus.set(None));
    for _ in 0..3 {
        assert_eq!(pushed_caret(&mut h, 500).1, []);
    }
}

// ---- layout and scrolling ----

#[test]
fn placeholder_shows_only_when_empty() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).placeholder("Name")
    });
    let c = default_theme(false).colors;
    let glyphs = |h: &mut Harness, role: Rgba| {
        h.now += 16;
        let frame = h.app.frame(h.now * MS).expect("frame");
        glyphs_in(&testing::instances(&frame.scene).glyphs, role).len()
    };
    h.app.repaint_all();
    assert_eq!(glyphs(&mut h, c.on_surface_muted), 4, "\"Name\"");
    h.app.repaint_all();
    assert_eq!(glyphs(&mut h, c.on_surface), 0);

    let b = h.buffer;
    h.app.update(move || b.update(|b| b.insert("Al")));
    assert_eq!(glyphs(&mut h, c.on_surface_muted), 0, "hidden");
    h.app.repaint_all();
    assert_eq!(glyphs(&mut h, c.on_surface), 2, "\"Al\"");

    h.app.update(move || b.update(|b| b.set_text("")));
    assert_eq!(glyphs(&mut h, c.on_surface_muted), 4, "back");
}

#[test]
fn single_line_scrolls_to_keep_caret_inside() {
    // A 200 dp field: its text area runs from 16 to 184 dp.
    let mut h = harness(200.0, EditBuffer::new(""), text_field);
    assert_eq!(frame_of(&h.app, &h.field).h, 44.0, "the minimum height");
    h.tap(100.0, 24.0, 100);
    h.commit("the quick brown fox jumps over the lazy dog");
    h.frames(1);
    let laid = AppCounts::of(&h.app).layout_passes;
    h.frames(3);
    assert_eq!(
        AppCounts::of(&h.app).layout_passes,
        laid,
        "scrolling moves the paint only, never the layout"
    );
    assert_eq!(frame_of(&h.app, &h.field).h, 44.0, "still one line");
    let [x, ..] = h.shown_caret();
    let right = 200.0 - PAD_X;
    assert!(
        (x + 2.0 - (right - 8.0)).abs() < 0.01,
        "the caret at the end sits 8 dp inside: x = {x}"
    );

    // Home brings the text's start back to the box's start.
    assert!(h.app.key_event(KeyEvent::new(Key::Home, NONE)));
    h.frames(3);
    let [x, ..] = h.shown_caret();
    assert!((x - PAD_X).abs() < 0.01, "scrolled back to 0: x = {x}");
}

#[test]
fn multiline_grows_then_scrolls() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).multiline(2, Some(4))
    });
    let height = |h: &Harness| frame_of(&h.app, &h.field).h;
    let lines = |n: f32| n * LINE + 2.0 * PAD_Y;
    assert!((height(&h) - lines(2.0)).abs() < 0.01, "{}", height(&h));
    h.tap(100.0, 30.0, 100);
    assert_eq!(started(&h.app.take_requests()), [InputKind::Multiline]);

    h.commit("one\ntwo\nthree");
    h.frames(2);
    assert!(
        (height(&h) - lines(3.0)).abs() < 0.01,
        "grows: {}",
        height(&h)
    );

    h.commit("\nfour\nfive\nsix");
    h.frames(3);
    assert!(
        (height(&h) - lines(4.0)).abs() < 0.01,
        "stops: {}",
        height(&h)
    );
    assert_eq!(h.text(), "one\ntwo\nthree\nfour\nfive\nsix");
    // The caret, on the sixth line, shows on the box's last line.
    let [_, y, _, ch] = h.shown_caret();
    assert!(
        (y + ch - (PAD_Y + 4.0 * LINE)).abs() < 0.05,
        "the caret's line is the last one shown: y = {y}"
    );

    // Ctrl+Home scrolls back to the first line.
    let ctrl = Modifiers { ctrl: true, ..NONE };
    assert!(h.app.key_event(KeyEvent::new(Key::Home, ctrl)));
    h.frames(3);
    let [_, y, ..] = h.shown_caret();
    assert!((y - PAD_Y).abs() < 0.05, "y = {y}");
}

// ---- secrets ----

#[test]
fn secret_field_masks_and_reveal_switches_config() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    let c = default_theme(false).colors;
    h.tap(100.0, 24.0, 100);
    assert_eq!(
        started(&h.app.take_requests()),
        [InputKind::Secret { revealed: false }]
    );
    h.commit("abc");
    let text = |h: &mut Harness| secret_glyphs(h, c.on_surface);
    let shown = text(&mut h);
    assert_eq!(shown.len(), 3, "one bullet per grapheme");
    // Glyph boxes, since a glyph's atlas cell depends on its subpixel offset.
    let tall = |g: &GlyphInstance| g.bounds[3];
    assert!(
        shown.iter().all(|g| tall(g) == tall(&shown[0])),
        "all bullets"
    );

    // A masked secret never copies or cuts.
    h.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll));
    h.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    h.app.ime_edit(ImeEdit::Menu(MenuAction::Cut));
    let requests = h.app.take_requests();
    assert!(
        !requests
            .iter()
            .any(|r| matches!(r, PlatformRequest::Copy { .. })),
        "no copy of a masked secret: {requests:?}"
    );
    assert_eq!(h.text(), "abc", "no cut");
    assert_eq!(h.selection(), 0..3, "select all works");

    // The eye at the trailing edge reveals it, which restarts the keyboard.
    h.tap(400.0 - 24.0, 24.0, 1_000);
    assert_eq!(h.focused(), h.field.get(), "the eye leaves the focus alone");
    assert_eq!(
        started(&h.app.take_requests()),
        [InputKind::Secret { revealed: true }]
    );
    assert_eq!(
        h.app.input_config().map(|c| c.kind),
        Some(InputKind::Secret { revealed: true })
    );
    let shown = text(&mut h);
    assert_eq!(shown.len(), 3);
    assert!(
        tall(&shown[0]) < tall(&shown[1]),
        "the text itself: a, then a taller b"
    );

    revealed_copies_as_sensitive_and_masks_again(&mut h);
}

/// The glyphs in `ink` of a frame drawn now, in [`secret_field_masks_and_reveal_switches_config`].
fn secret_glyphs(h: &mut Harness, ink: Rgba) -> Vec<GlyphInstance> {
    h.app.repaint_all();
    h.now += 16;
    let frame = h.app.frame(h.now * MS).expect("frame");
    glyphs_in(&testing::instances(&frame.scene).glyphs, ink)
}

/// [`secret_field_masks_and_reveal_switches_config`] once revealed: a copy is sensitive, a
/// cut deletes nothing, and the eye masks it again.
fn revealed_copies_as_sensitive_and_masks_again(h: &mut Harness) {
    // Revealed, it copies as sensitive, and still never cuts.
    h.app.ime_edit(ImeEdit::Menu(MenuAction::Copy));
    h.app.ime_edit(ImeEdit::Menu(MenuAction::Cut));
    let copies: Vec<bool> = h
        .app
        .take_requests()
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::Copy { sensitive, .. } => Some(*sensitive),
            _ => None,
        })
        .collect();
    assert_eq!(copies, [true]);
    assert_eq!(h.text(), "abc");

    h.tap(400.0 - 24.0, 24.0, 1_000);
    assert_eq!(
        started(&h.app.take_requests()),
        [InputKind::Secret { revealed: false }],
        "masked again"
    );
}

#[test]
fn secret_field_over_a_plain_buffer_hides_its_text_from_the_keyboard() {
    // `secret_field` wants `EditBuffer::new_secret`; given a plain buffer, the keyboard
    // still reads bullets, in release builds too.
    let mut h = harness(400.0, EditBuffer::new(""), secret_field);
    h.tap(100.0, 24.0, 100);
    h.commit("hunter2");
    assert_eq!(h.text(), "hunter2");
    assert_eq!(h.app.ime_text(ImeText::Before(32)), Some("•••••••".into()));
    h.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll));
    assert_eq!(h.app.ime_text(ImeText::Selected), Some("•••••••".into()));
}

#[test]
fn a_revealed_secret_field_over_a_plain_buffer_is_never_cached() {
    // I2: the text is a secret because the field is one, as it is to the keyboard, so a
    // revealed password is not kept in the paragraph cache (nor sent to the font thread).
    let mut h = harness(400.0, EditBuffer::new(""), secret_field);
    h.tap(100.0, 24.0, 100);
    // The eye's two labels are laid out (and cached) once each first.
    h.tap(400.0 - 24.0, 24.0, 1_000);
    h.tap(400.0 - 24.0, 24.0, 1_000);
    h.commit("hunter2");
    h.frames(2);
    let cached = h.app.text_painter_mut().cached_paragraphs();
    h.tap(400.0 - 24.0, 24.0, 1_000);
    h.frames(2);
    assert_eq!(
        h.app.input_config().map(|c| c.kind),
        Some(InputKind::Secret { revealed: true })
    );
    assert_eq!(
        h.app.text_painter_mut().cached_paragraphs(),
        cached,
        "the revealed password is not kept"
    );
}

#[test]
fn composing_underline_shows_only_while_focused() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    let underlines = |h: &mut Harness| {
        let ink = to_linear_premul(default_theme(false).colors.on_surface);
        testing::instances(&h.scene().scene)
            .quads
            .iter()
            .filter(|q| q.fill == ink && (q.bounds[3] - SCALE).abs() < 0.01)
            .count()
    };
    // App code marks a composing range on the field while it has no focus: no underline,
    // as the keyboard is not composing there.
    let b = h.buffer;
    h.app
        .update(move || b.update(|b| b.set_composing_region_utf16(0, 5)));
    assert_eq!(underlines(&mut h), 0);
    // Focused, the same range shows.
    let (focus, field) = (h.focus, h.field.get());
    h.app.update(move || focus.set(field));
    assert_eq!(underlines(&mut h), 1);
}

#[test]
fn capitalize_reaches_the_keyboard() {
    let caps = |make: fn(Signal<EditBuffer>) -> TextField| {
        let mut h = harness(400.0, EditBuffer::new(""), make);
        h.tap(100.0, 24.0, 100);
        h.app.input_config().map(|c| c.capitalize)
    };
    // Plain text defaults to sentences; other kinds and secrets to none.
    assert_eq!(caps(text_field), Some(Capitalize::Sentences));
    assert_eq!(
        caps(|b| text_field(b).kind(InputKind::Email)),
        Some(Capitalize::None)
    );
    assert_eq!(
        caps(|b| text_field(b).capitalize(Capitalize::Words)),
        Some(Capitalize::Words)
    );
    assert_eq!(
        caps(|b| text_field(b)
            .multiline(2, None)
            .capitalize(Capitalize::None)),
        Some(Capitalize::None)
    );
    // A secret never asks for capitals: the keyboard would change what is typed unseen.
    assert_eq!(
        caps(|b| secret_field(b).capitalize(Capitalize::Words)),
        Some(Capitalize::None)
    );
}

#[test]
fn a_secret_field_secures_a_plain_buffer_before_collapsing() {
    // The collapse rewrites the text; on a plain buffer the old text would be freed unwiped.
    let mut h = harness(400.0, EditBuffer::new("ab\ncd"), secret_field);
    let buffer = h.buffer;
    let (text, secret) = h
        .app
        .update(move || buffer.with(|b| (b.text().to_owned(), b.is_secret())));
    assert_eq!(text, "ab cd", "the line break is collapsed at build");
    assert!(
        secret,
        "the buffer turned secret before its text was rewritten"
    );
}

#[test]
fn one_line_field_filters_newlines_and_reports_changes() {
    let changes: Rc<RefCell<Vec<String>>> = Rc::default();
    let actions = Rc::new(Cell::new(0));
    let (ch, ac) = (changes.clone(), actions.clone());
    let mut h = harness(400.0, EditBuffer::new("ab"), move |b| {
        text_field(b)
            .on_change(move |t| ch.borrow_mut().push(t.to_owned()))
            .on_enter(EnterAction::Go, move || ac.set(ac.get() + 1))
    });
    h.tap(300.0, 24.0, 100);
    assert_eq!(
        h.app.input_config().map(|c| c.action),
        Some(EnterAction::Go)
    );
    h.commit("c\r\nd\n");
    assert_eq!(h.text(), "abc d ", "each line break becomes one space");
    assert_eq!(h.selection(), 6..6, "the caret stays after the text");
    assert!(h.app.paste("x\ny"));
    assert_eq!(h.text(), "abc d x y");
    assert_eq!(
        *changes.borrow(),
        ["abc d ", "abc d x y"],
        "on_change never sees a newline"
    );
    assert!(h.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(actions.get(), 1, "Enter is the action");

    // A multiline field keeps them.
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).multiline(1, None)
    });
    h.tap(100.0, 24.0, 100);
    h.commit("a\nb");
    assert_eq!(h.text(), "a\nb");
}

#[test]
fn crlf_becomes_one_space_and_the_selection_follows() {
    let mut h = harness(400.0, EditBuffer::new(""), text_field);
    let b = h.buffer;
    // "b\r\nc" selected, "c" composing (UTF-16 units, the same as bytes here).
    h.app.update(move || {
        b.update(|b| {
            b.set_text("a\r\nb\r\nc");
            b.select(3, 7);
            b.set_composing_region_utf16(6, 7);
        })
    });
    assert_eq!(h.text(), "a b c");
    assert_eq!(h.selection(), 2..5);
    assert_eq!(
        h.app.update(move || b.with(EditBuffer::composing)),
        Some(4..5)
    );
    // A lone CR or LF and a CR LF pair in one run: one space each.
    h.app.update(move || {
        b.update(|b| {
            b.set_text("x\n\r\n\ry");
            b.select(6, 6);
        })
    });
    assert_eq!(h.text(), "x   y");
    assert_eq!(h.selection(), 5..5);

    // Where UTF-16 units and bytes differ: "é" is 2 bytes and 1 unit, the emoji 4 bytes
    // and 2 units. "x" composing (units 5..6, bytes 8..9), the caret before it.
    h.app.update(move || {
        b.update(|b| {
            b.set_text("é\r\n😀x");
            b.set_caret(8);
            b.set_composing_region_utf16(5, 6);
        })
    });
    assert_eq!(h.text(), "é 😀x");
    assert_eq!(h.selection(), 7..7);
    let composing = move |h: &mut Harness| {
        h.app
            .update(move || b.with(|b| (b.composing(), b.composing_utf16())))
    };
    assert_eq!(composing(&mut h), (Some(7..8), Some((4, 5))));
    // A composition over the emoji and "x": units 3..6, bytes 4..9 before; after, bytes
    // and units move by different amounts.
    h.app.update(move || {
        b.update(|b| {
            b.set_text("é\r\n😀x");
            b.set_composing_region_utf16(3, 6);
        })
    });
    assert_eq!(composing(&mut h), (Some(3..8), Some((2, 5))));

    // A composition that starts between a CR and its LF starts after the space.
    h.app.update(move || {
        b.update(|b| {
            b.set_text("a\r\nb");
            b.set_composing_region_utf16(2, 4);
        })
    });
    assert_eq!(h.text(), "a b");
    assert_eq!(composing(&mut h), (Some(2..3), Some((2, 3))));
}

#[test]
fn many_line_breaks_collapse_in_one_pass() {
    let mut h = harness(400.0, EditBuffer::new(""), text_field);
    h.tap(100.0, 24.0, 100);
    h.commit(&"a\r\n".repeat(20_000));
    assert_eq!(h.text(), "a ".repeat(20_000));
    assert_eq!(h.selection(), 40_000..40_000, "the caret at the end");
}

#[test]
fn on_change_may_change_the_buffer() {
    let changes: Rc<RefCell<Vec<String>>> = Rc::default();
    let ch = changes.clone();
    let mut h = harness(400.0, EditBuffer::new(""), move |b| {
        text_field(b).on_change(move |t| {
            ch.borrow_mut().push(t.to_owned());
            // Reading the buffer, then changing it, from inside the handler.
            let upper = b.with(|b| b.text().to_uppercase());
            if upper != t {
                b.update(|b| {
                    b.set_text(&upper);
                    b.set_caret(upper.len());
                });
            }
        })
    });
    h.tap(100.0, 24.0, 100);
    h.commit("abc");
    h.frames(1);
    assert_eq!(h.text(), "ABC");
    assert_eq!(*changes.borrow(), ["abc", "ABC"]);
}

#[test]
fn multiline_heights_match_the_painted_lines_at_large_font_scale() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).multiline(2, Some(3))
    });
    const FONT_SCALE: f32 = 1.7;
    h.app.set_font_scale(FONT_SCALE);
    // The very first frame at the new scale, not one at the old line height.
    h.frames(1);
    // A line as the text is laid out: body type at 16 dp × the font scale × the scale.
    let style = TextStyle::new(16.0 * (SCALE * FONT_SCALE))
        .with_line_height(1.5)
        .with_editable(true);
    let line = painter().layout("x", &style, None).line_px / SCALE;
    let height = |h: &Harness| frame_of(&h.app, &h.field).h - 2.0 * PAD_Y;
    assert_eq!(height(&h), 2.0 * line, "two lines at least");
    h.tap(100.0, 30.0, 100);
    h.commit("a\nb\nc\nd");
    h.frames(3);
    assert_eq!(height(&h), 3.0 * line, "three at most");
    // The caret's line, the last one shown, ends at the box's bottom.
    let [_, y, _, ch] = h.shown_caret();
    assert!((y + ch - (PAD_Y + 3.0 * line)).abs() < 1e-3, "y = {y}");
}

#[test]
fn eye_shows_its_press() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    let pressed = to_linear_premul(default_theme(false).colors.surface_pressed);
    let shown = |h: &mut Harness| {
        testing::instances(&h.scene().scene)
            .quads
            .iter()
            .filter(|q| q.fill == pressed)
            .count()
    };
    assert_eq!(shown(&mut h), 0);
    h.now += 100;
    h.pointer(PointerPhase::Down, 400.0 - 24.0, 24.0);
    assert_eq!(shown(&mut h), 1, "the pressed background while held");
    h.now += 40;
    h.pointer(PointerPhase::Up, 400.0 - 24.0, 24.0);
    assert_eq!(shown(&mut h), 0, "gone on release");
}

#[test]
fn selection_shows_only_while_focused() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    let p = default_theme(false).colors.primary;
    let selection = to_linear_premul(Rgba(p.0, p.1, p.2, 0x55));
    let shown = |h: &mut Harness| {
        testing::instances(&h.scene().scene)
            .quads
            .iter()
            .filter(|q| q.fill == selection)
            .count()
    };
    // App code selects in a field that has no focus: kept, not shown.
    let b = h.buffer;
    h.app.update(move || b.update(|b| b.select(0, 5)));
    assert_eq!(shown(&mut h), 0);
    let (focus, field) = (h.focus, h.field.get());
    h.app.update(move || focus.set(field));
    assert_eq!(shown(&mut h), 1);
    h.app.update(move || focus.set(None));
    assert_eq!(shown(&mut h), 0);
    assert_eq!(h.selection(), 0..5);
}

// ---- focus ----

#[test]
fn focus_border_follows_focus() {
    let first = Slot::default();
    let second = Slot::default();
    let built: Built = Rc::default();
    let (f1, f2, b) = (first.clone(), second.clone(), built.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (one, two) = (signal(EditBuffer::new("a")), signal(EditBuffer::new("b")));
            *b.borrow_mut() = Some((one, cx.env().focus));
            column((probe(text_field(one), &f1), probe(text_field(two), &f2)))
                .gap(16.0)
                .build(cx)
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let (_, focus) = built.borrow().expect("built");
    let c = default_theme(false).colors;
    // (border width in dp, colour) of the two boxes, top first.
    let borders = |app: &mut App, t: i64| {
        app.repaint_all();
        let frame = app.frame(t * MS).expect("frame");
        let mut boxes: Vec<(f32, f32, [f32; 4])> = testing::instances(&frame.scene)
            .quads
            .iter()
            .filter(|q| q.border_width > 0.0)
            .map(|q| (q.bounds[1], q.border_width / SCALE, q.border))
            .collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        boxes
            .into_iter()
            .map(|(_, w, c)| (w, c))
            .collect::<Vec<_>>()
    };
    let rest = (1.0, to_linear_premul(c.field_border));
    let focused = (2.0, to_linear_premul(c.primary));
    assert_eq!(borders(&mut app, 0), [rest, rest]);

    let tap = |app: &mut App, y: f32, t: i64| {
        let (x, y) = (100.0 * SCALE, y * SCALE);
        app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, t * MS));
        app.pointer(PointerEvent::touch(
            PointerPhase::Up,
            0,
            x,
            y,
            (t + 40) * MS,
        ));
    };
    tap(&mut app, 24.0, 100);
    assert_eq!(app.update(move || focus.get_untracked()), first.get());
    assert_eq!(borders(&mut app, 150), [focused, rest]);
    tap(&mut app, 64.0 + 24.0, 1_000);
    assert_eq!(app.update(move || focus.get_untracked()), second.get());
    assert_eq!(borders(&mut app, 1_050), [rest, focused]);
    app.update(move || focus.set(None));
    assert_eq!(borders(&mut app, 1_100), [rest, rest]);
}

// ---- reveal ----

/// A page whose scroll view holds 700 dp of space, a field holding "hello", then 400 dp
/// more. Its bottom padding (where the keyboard's inset goes) is a signal.
struct Page {
    h: Harness,
    offset: Signal<f32>,
    inset: Signal<f32>,
}

type PageParts = (
    Signal<EditBuffer>,
    Signal<Option<ElementId>>,
    Signal<f32>,
    Signal<f32>,
);

fn gap(dp: f32) -> impl View {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

fn page() -> Page {
    let field = Slot::default();
    let built: Rc<RefCell<Option<PageParts>>> = Rc::default();
    let (f, b) = (field.clone(), built.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new("hello"));
            let (offset, inset) = (signal(0.0_f32), signal(0.0_f32));
            *b.borrow_mut() = Some((buffer, cx.env().focus, offset, inset));
            let root = cx.element();
            cx.bind_layout(root, move || LayoutStyle {
                padding: Edges {
                    bottom: inset.get(),
                    ..Edges::ZERO
                },
                ..LayoutStyle::default()
            });
            let scroll = scroll_view((gap(700.0), probe(text_field(buffer), &f), gap(400.0)))
                .offset(offset)
                .build(cx);
            cx.set_children(root, &[scroll]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (buffer, focus, offset, inset) = built.borrow().expect("built");
    Page {
        h: Harness {
            app,
            buffer,
            focus,
            field,
            now: 0,
        },
        offset,
        inset,
    }
}

impl Page {
    fn offset(&mut self) -> f32 {
        let o = self.offset;
        self.h.app.update(move || o.get_untracked())
    }

    /// Focuses the field (at 700..748 dp, fully shown), then the keyboard takes 400 dp.
    fn focus_then_keyboard(&mut self) {
        self.h.tap(200.0, 724.0, 100);
        assert_eq!(self.h.focused(), self.h.field.get());
        self.h.frames(3);
        assert_eq!(self.offset(), 0.0, "the caret already shows: no scroll");
        let inset = self.inset;
        self.h.app.update(move || inset.set(400.0));
        self.h.frames(3);
    }
}

/// The offset that shows the caret's line (13.6 dp into the 48 dp box, one line tall)
/// plus 16 dp at the bottom of a 400 dp viewport.
fn revealed_offset() -> f32 {
    let caret_bottom = 700.0 + (44.0 - LINE) / 2.0 + LINE;
    caret_bottom + 16.0 - 400.0
}

#[test]
fn reveal_follows_viewport_shrink() {
    let mut p = page();
    p.focus_then_keyboard();
    let o = p.offset();
    assert!(
        (o - revealed_offset()).abs() < 0.05,
        "the caret plus 16 dp shows above the keyboard: {o}"
    );
    // It stays put while nothing changes.
    p.h.frames(40);
    assert!((p.offset() - o).abs() < 1e-3);
}

#[test]
fn reveal_does_not_fight_user_scroll() {
    let mut p = page();
    p.focus_then_keyboard();
    let revealed = p.offset();
    assert!((revealed - revealed_offset()).abs() < 0.05, "{revealed}");

    // The user drags the page down by 200 dp, slowly, from the space above the field, and
    // holds still; text comes in while the finger is down.
    let x = 200.0 * SCALE;
    let mut t = p.h.now + 100;
    let touch = |phase, y: f32, t: i64| PointerEvent::touch(phase, 0, x, y * SCALE, t * MS);
    p.h.app.pointer(touch(PointerPhase::Down, 100.0, t));
    let mut held = None;
    for i in 1..=30 {
        t += 16;
        let y = 100.0 + 10.0 * (i as f32).min(20.0);
        p.h.app.pointer(touch(PointerPhase::Move, y, t));
        if i == 22 {
            p.h.commit("!");
        }
        p.h.app.frame(t * MS);
        if i >= 22 {
            let o = p.offset();
            let held = *held.get_or_insert(o);
            assert!(
                (o - held).abs() < 1e-3,
                "the caret is not snapped back while the finger is down: {o} after {held}"
            );
        }
    }
    let scrolled = held.expect("held");
    assert!(
        scrolled < revealed - 150.0,
        "it followed the drag: {scrolled}"
    );
    assert_eq!(p.h.text(), "hello!");

    // Once the finger lifts, the caret the commit moved is shown again.
    t += 16;
    p.h.app.pointer(touch(PointerPhase::Up, 300.0, t));
    p.h.now = t;
    p.h.frames(60);
    let o = p.offset();
    assert!((o - revealed_offset()).abs() < 0.05, "{o}");
}

// ---- handles and the selection menu ----

/// The bottom of the text's one line in a 48 dp field at the top of the window, where
/// handles hang from.
const LINE_BOTTOM: f32 = (44.0 - LINE) / 2.0 + LINE;
/// A handle's teardrop, in dp.
const HANDLE: f32 = 22.0;

impl Harness {
    fn pointer(&mut self, phase: PointerPhase, x: f32, y: f32) {
        self.app.pointer(PointerEvent::touch(
            phase,
            0,
            x * SCALE,
            y * SCALE,
            self.now * MS,
        ));
    }

    /// A finger down at (`x`, `y`) dp `after_ms` after the last event, held until its
    /// long press fires (500 ms, in a frame). It stays down.
    fn hold(&mut self, x: f32, y: f32, after_ms: i64) {
        self.now += after_ms;
        self.pointer(PointerPhase::Down, x, y);
        self.now += 500;
        self.app.frame(self.now * MS);
    }

    /// The finger moves to (`x`, `y`) 16 ms later, then a frame.
    fn drag_to(&mut self, x: f32, y: f32) {
        self.now += 16;
        self.pointer(PointerPhase::Move, x, y);
        self.frames(1);
    }

    /// The finger lifts at (`x`, `y`) 16 ms later, then two frames (the geometry the
    /// handles follow is published a frame late).
    fn lift(&mut self, x: f32, y: f32) {
        self.now += 16;
        self.pointer(PointerPhase::Up, x, y);
        self.frames(2);
    }

    /// A drag from (`x0`, `y0`) to (`x1`, `y1`) in four steps, then the lift.
    fn drag(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        self.now += 400;
        self.pointer(PointerPhase::Down, x0, y0);
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            self.drag_to(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        }
        self.lift(x1, y1);
    }

    /// A repainted frame 16 ms after the last one.
    fn scene(&mut self) -> framebind_core::FrameOutput {
        self.app.repaint_all();
        self.now += 16;
        self.app.frame(self.now * MS).expect("a frame")
    }

    /// The teardrops showing (22 dp primary quads), in dp: x, y, w, h.
    fn handles(&mut self) -> Vec<[f32; 4]> {
        let primary = to_linear_premul(default_theme(false).colors.primary);
        let side = HANDLE * SCALE;
        testing::instances(&self.scene().scene)
            .quads
            .iter()
            .filter(|q| {
                q.fill == primary
                    && (q.bounds[2] - side).abs() < 0.01
                    && (q.bounds[3] - side).abs() < 0.01
            })
            .map(|q| q.bounds.map(|v| v / SCALE))
            .collect()
    }

    /// The menu's buttons, left to right, with each one's centre in dp: the primary
    /// labels inside the menu's box (a `Surface` quad without a border; a secret's eye
    /// label is primary too), one run of glyphs per button.
    fn menu(&mut self) -> Vec<(&'static str, (f32, f32))> {
        let surface = to_linear_premul(default_theme(false).colors.surface);
        let line = to_linear_premul(default_theme(false).colors.separator);
        let frame = self.scene();
        let i = testing::instances(&frame.scene);
        let boxes: Vec<[f32; 4]> = i
            .quads
            .iter()
            .filter(|q| q.fill == surface && q.border == line)
            .map(|q| q.bounds.map(|v| v / SCALE))
            .collect();
        let mut glyphs: Vec<[f32; 4]> = glyphs_in(&i.glyphs, default_theme(false).colors.primary)
            .iter()
            .map(|g| g.bounds.map(|v| v / SCALE))
            .filter(|b| {
                let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
                boxes
                    .iter()
                    .any(|m| (m[0]..=m[0] + m[2]).contains(&x) && (m[1]..=m[1] + m[3]).contains(&y))
            })
            .collect();
        glyphs.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // Buttons are 16 dp of padding apart on each side; a label's own gaps are less.
        let mut runs: Vec<Vec<[f32; 4]>> = Vec::new();
        for g in glyphs {
            match runs.last_mut() {
                Some(run) if g[0] - run.last().map_or(0.0, |l| l[0] + l[2]) < 16.0 => run.push(g),
                _ => runs.push(vec![g]),
            }
        }
        runs.iter()
            .map(|run| {
                let label = match run.len() {
                    3 => "Cut",
                    4 => "Copy",
                    5 => "Paste",
                    9 | 10 => "Select all",
                    n => panic!("a label of {n} glyphs"),
                };
                let (l, r) = (run[0][0], run[run.len() - 1][0] + run[run.len() - 1][2]);
                let (t, b) = (run[0][1], run[0][1] + run[0][3]);
                (label, ((l + r) / 2.0, (t + b) / 2.0))
            })
            .collect()
    }

    /// The menu's box in dp, the one `Surface` quad with the raised level's `Separator` line:
    /// x, y, w, h.
    fn menu_box(&mut self) -> [f32; 4] {
        let surface = to_linear_premul(default_theme(false).colors.surface);
        let line = to_linear_premul(default_theme(false).colors.separator);
        let frame = self.scene();
        let quads: Vec<[f32; 4]> = testing::instances(&frame.scene)
            .quads
            .iter()
            .filter(|q| q.fill == surface && q.border == line)
            .map(|q| q.bounds.map(|v| v / SCALE))
            .collect();
        assert_eq!(quads.len(), 1, "{quads:?}");
        quads[0]
    }

    fn labels(&mut self) -> Vec<&'static str> {
        self.menu().into_iter().map(|(l, _)| l).collect()
    }

    /// Taps the menu's `label` button.
    fn tap_menu(&mut self, label: &str) {
        let menu = self.menu();
        let &(_, (x, y)) = menu
            .iter()
            .find(|(l, _)| *l == label)
            .unwrap_or_else(|| panic!("no {label} in {menu:?}"));
        self.tap(x, y, 400);
    }

    fn anchor_focus(&mut self) -> (usize, usize) {
        let b = self.buffer;
        self.app.update(move || b.with(|b| (b.anchor(), b.focus())))
    }
}

/// The x (dp, in a field at the window's left) of the caret before `byte` of `text`.
fn at(text: &str, byte: usize) -> f32 {
    PAD_X + caret_x(text, byte)
}

/// The text of the copies requested, and whether each is sensitive.
fn copies(requests: &[PlatformRequest]) -> Vec<(String, bool)> {
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::Copy {
                text, sensitive, ..
            } => Some((text.clone(), *sensitive)),
            _ => None,
        })
        .collect()
}

// ---- selection ----

#[test]
fn long_press_selects_word_and_shows_menu() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), 24.0, 100);
    assert_eq!(h.focused(), h.field.get(), "a long press focuses the field");
    assert_eq!(h.selection(), 6..11, "the word under the finger");
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste", "Select all"]);
    assert_eq!(h.handles().len(), 2, "both selection handles");

    // At the window's top there is no room above, so the menu sits below the selection
    // and its handles. The menu is a surface quad with the raised level's line.
    let [_, top, ..] = h.menu_box();
    assert!(
        (top - (LINE_BOTTOM + HANDLE + 8.0)).abs() < 0.01,
        "8 dp below the handles: {top}"
    );

    // With room above, it floats 8 dp above the selection.
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        column((gap(300.0), text_field(b)))
    });
    h.hold(at(TEXT, 8), 300.0 + 24.0, 100);
    h.lift(at(TEXT, 8), 300.0 + 24.0);
    assert_eq!(h.selection(), 6..11);
    let [_, top, _, height] = h.menu_box();
    let selection_top = 300.0 + LINE_BOTTOM - LINE;
    assert!(
        (top + height - (selection_top - 8.0)).abs() < 0.01,
        "8 dp above: {}",
        top + height
    );
}

#[test]
fn dragging_after_long_press_extends_by_word() {
    const TEXT: &str = "one two three four";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 5), 24.0, 100);
    assert_eq!(h.selection(), 4..7, "\"two\"");
    // Into "three": the selection grows to its end.
    h.drag_to(at(TEXT, 10), 26.0);
    assert_eq!(h.selection(), 4..13);
    assert_eq!(h.labels(), Vec::<&str>::new(), "no menu while dragging");
    // Back over "two" and into "one": the anchor is the end of "two" now.
    h.drag_to(at(TEXT, 1), 26.0);
    assert_eq!(h.selection(), 0..7);
    assert_eq!(h.anchor_focus(), (7, 0));
    h.lift(at(TEXT, 1), 26.0);
    assert_eq!(h.selection(), 0..7, "the lift changes nothing");
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste", "Select all"]);
}

/// A long press at (`x`, `y`) dp, then the lift, on a fresh field over `text` (a multiline
/// one of five lines when `multiline`): the selection, the menu's labels and how many
/// handles show.
fn long_press(
    text: &'static str,
    multiline: bool,
    (x, y): (f32, f32),
) -> (std::ops::Range<usize>, Vec<&'static str>, usize) {
    let mut h = harness(400.0, EditBuffer::new(text), move |b| {
        let f = text_field(b);
        if multiline { f.multiline(5, None) } else { f }
    });
    h.hold(x, y, 100);
    h.lift(x, y);
    (h.selection(), h.labels(), h.handles().len())
}

#[test]
fn long_press_off_the_text_places_the_caret() {
    const TEXT: &str = "hi\n\nyo";
    let line = |n: f32| PAD_Y + (n + 0.5) * LINE;
    let caret = |at: usize| (at..at, vec!["Paste", "Select all"], 1);
    // Below the last line, over the end of "yo": the caret goes to the end.
    assert_eq!(
        long_press(TEXT, true, (at(TEXT, 6) - 1.0, line(3.0))),
        caret(6)
    );
    // On the empty middle line.
    assert_eq!(long_press(TEXT, true, (PAD_X + 40.0, line(1.0))), caret(3));
    // Right of "hi".
    assert_eq!(
        long_press(TEXT, true, (at(TEXT, 2) + 40.0, line(0.0))),
        caret(2)
    );
    // On "yo" itself: the word.
    assert_eq!(
        long_press(TEXT, true, (at(TEXT, 5), line(2.0))),
        (4..6, vec!["Cut", "Copy", "Paste", "Select all"], 2)
    );
    // One line: right of the text.
    assert_eq!(
        long_press("hello", false, (at("hello", 5) + 60.0, 24.0)),
        caret(5)
    );
}

#[test]
fn off_the_text_double_tap_and_drag_move_the_caret() {
    const TEXT: &str = "hi\n\nyo";
    let line = |n: f32| PAD_Y + (n + 0.5) * LINE;
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        text_field(b).multiline(5, None)
    });
    // A double tap on the empty middle line: the caret and the menu, nothing selected.
    h.tap(PAD_X + 40.0, line(1.0), 100);
    h.tap(PAD_X + 40.0, line(1.0), 100);
    h.frames(2);
    assert_eq!(h.selection(), 3..3);
    assert_eq!(h.labels(), ["Paste", "Select all"]);

    // A drag after a long press past the end of "hi" moves the caret, not words.
    h.hold(at(TEXT, 2) + 40.0, line(0.0), 400);
    assert_eq!(h.selection(), 2..2);
    h.drag_to(at(TEXT, 1), line(0.0));
    assert_eq!(h.selection(), 1..1);
    h.drag_to(at(TEXT, 5), line(2.0));
    assert_eq!(h.selection(), 5..5);
    h.lift(at(TEXT, 5), line(2.0));
    assert_eq!(h.selection(), 5..5);
}

#[test]
fn handle_drag_moves_selection_end_and_crosses_over() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.selection(), 6..11);
    // The end handle hangs right of its tip, the start handle left of its tip.
    let mut handles = h.handles();
    handles.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let start_tip = (at(TEXT, 6), LINE_BOTTOM);
    let end_tip = (at(TEXT, 11), LINE_BOTTOM);
    assert_eq!(handles.len(), 2);
    assert!(
        (handles[0][0] + HANDLE - start_tip.0).abs() < 0.01,
        "{handles:?}"
    );
    assert!((handles[1][0] - end_tip.0).abs() < 0.01, "{handles:?}");
    assert!(handles.iter().all(|h| (h[1] - LINE_BOTTOM).abs() < 0.01));

    // The end handle, grabbed 11 dp right of and below its tip, to the text's end. The
    // point asked about moves with the finger from the middle of the tip's line.
    let grab = |tip: (f32, f32), dx: f32| (tip.0 + dx, tip.1 + 11.0);
    h.drag(grab(end_tip, 11.0), grab((at(TEXT, 17), LINE_BOTTOM), 11.0));
    assert_eq!(h.selection(), 6..17);
    assert_eq!(h.labels().len(), 4, "the menu is back on release");

    // The same handle, left past the start: they cross, and the start stays anchored.
    let end_tip = (at(TEXT, 17), LINE_BOTTOM);
    h.drag(grab(end_tip, 11.0), grab((at(TEXT, 0), LINE_BOTTOM), 11.0));
    assert_eq!(h.selection(), 0..6);
    assert_eq!(h.anchor_focus(), (6, 0));

    // Now the start handle is at 0: right past the end at 6, to after "brave".
    let start_tip = (at(TEXT, 0), LINE_BOTTOM);
    h.drag(
        grab(start_tip, -11.0),
        grab((at(TEXT, 11), LINE_BOTTOM), -11.0),
    );
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.anchor_focus(), (6, 11));
}

#[test]
fn multiline_handle_drag_stays_on_its_line() {
    // Two lines: the first ends 12 + 20.8 dp down the box, the second 20.8 dp lower.
    const TEXT: &str = "first line\nsecond line";
    const SECOND: &str = "second line";
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        text_field(b).multiline(2, Some(2))
    });
    let first_bottom = PAD_Y + LINE;
    let second_bottom = first_bottom + LINE;

    // "first", its end handle grabbed low in its touch box (28 dp below the tip), then
    // moved sideways: the end stays on the first line.
    h.hold(at(TEXT, 2), first_bottom - 10.0, 100);
    h.lift(at(TEXT, 2), first_bottom - 10.0);
    assert_eq!(h.selection(), 0..5);
    let tip = (at(TEXT, 5), first_bottom);
    h.drag(
        (tip.0 + 11.0, tip.1 + 28.0),
        (at(TEXT, 8) + 11.0, tip.1 + 28.0),
    );
    assert_eq!(h.selection(), 0..8, "\"first li\", not the second line");

    // "second", its end handle grabbed at the very top of its box: still the second line.
    h.hold(PAD_X + caret_x(SECOND, 2), second_bottom - 10.0, 400);
    h.lift(PAD_X + caret_x(SECOND, 2), second_bottom - 10.0);
    assert_eq!(h.selection(), 11..17);
    let tip = (PAD_X + caret_x(SECOND, 6), second_bottom);
    h.drag(
        (tip.0 + 11.0, tip.1 + 1.0),
        (PAD_X + caret_x(SECOND, 9) + 11.0, tip.1 + 1.0),
    );
    assert_eq!(h.selection(), 11..20, "\"second li\", not the first line");
}

// ---- the menu ----

#[test]
fn menu_placement_follows_a_scrolled_scroll_view() {
    // The field is laid out 700 dp down the scroll view's content (1148 dp tall). A
    // 400 dp bottom inset leaves a 400 dp viewport, so it scrolls up to 748 dp.
    let mut p = page();
    let selection_top = |field_top: f32| field_top + LINE_BOTTOM - LINE;
    let (offset, inset) = (p.offset, p.inset);
    p.h.app.update(move || inset.set(400.0));
    p.h.frames(3);
    p.h.app.update(move || offset.set(400.0));
    p.h.frames(3);
    assert_eq!(p.offset(), 400.0);

    // Scrolled by 400 dp it shows at 300 dp: room above, so the menu floats 8 dp above.
    p.h.hold(at("hello", 2), 324.0, 100);
    p.h.lift(at("hello", 2), 324.0);
    assert_eq!(p.h.selection(), 0..5);
    assert_eq!(p.offset(), 400.0, "no reveal: the caret shows");
    let [_, top, _, height] = p.h.menu_box();
    assert!(
        (top + height - (selection_top(300.0) - 8.0)).abs() < 0.01,
        "above: {}",
        top + height
    );

    // Scrolled by 690 dp it shows 10 dp from the window's top, where the menu does not
    // fit above: the scroll's transform counts, not the field's layout position.
    p.h.app.update(move || offset.set(690.0));
    p.h.frames(3);
    assert_eq!(p.offset(), 690.0);
    let [_, top, ..] = p.h.menu_box();
    assert!(
        (top - (10.0 + LINE_BOTTOM + HANDLE + 8.0)).abs() < 0.01,
        "below the handles: {top}"
    );
}

#[test]
fn menu_shows_only_applicable_actions() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste", "Select all"]);
    h.tap_menu("Select all");
    assert_eq!(h.selection(), 0..17);
    assert_eq!(h.labels(), Vec::<&str>::new(), "an action hides the menu");

    // A caret: a tap on its handle shows Paste and Select all, and a second one hides it.
    h.tap(at(TEXT, 3), 24.0, 400);
    assert_eq!(h.selection(), 3..3);
    h.frames(1);
    assert_eq!(h.labels(), Vec::<&str>::new());
    let handle = (at(TEXT, 3) + 1.0, LINE_BOTTOM + 11.0);
    h.tap(handle.0, handle.1, 400);
    assert_eq!(h.labels(), ["Paste", "Select all"]);
    assert_eq!(
        h.selection(),
        3..3,
        "a tap on the handle does not move the caret"
    );
    h.tap(handle.0, handle.1, 400);
    assert_eq!(h.labels(), Vec::<&str>::new());

    // Everything selected: no Select all.
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    h.hold(at("hello", 2), 24.0, 100);
    h.lift(at("hello", 2), 24.0);
    assert_eq!(h.selection(), 0..5);
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste"]);

    // An empty field: only Paste.
    let mut h = harness(400.0, EditBuffer::new(""), text_field);
    h.tap(100.0, 24.0, 100);
    h.frames(1);
    h.tap(PAD_X + 1.0, LINE_BOTTOM + 11.0, 400);
    assert_eq!(h.labels(), ["Paste"]);
}

#[test]
fn masked_secret_menu_has_no_copy() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    h.tap(100.0, 24.0, 100);
    h.commit("abc def");
    h.frames(2);
    // A long press on a masked secret selects all of it, as Android does: words would
    // show where the spaces are.
    h.hold(PAD_X + 10.0, 24.0, 400);
    h.lift(PAD_X + 10.0, 24.0);
    assert_eq!(h.selection(), 0..7);
    assert_eq!(h.labels(), ["Paste"], "no Cut, no Copy");
    // Part of it, selected by the keyboard: Select all comes back, Copy and Cut do not.
    assert!(h.app.ime_edit(ImeEdit::SetSelection { start: 0, end: 3 }));
    h.frames(1);
    assert_eq!(h.labels(), ["Paste", "Select all"]);
    h.tap_menu("Paste");
    let requests = h.app.take_requests();
    assert!(requests.contains(&PlatformRequest::Paste), "{requests:?}");
    assert_eq!(copies(&requests), []);
}

#[test]
fn revealed_secret_copy_is_sensitive() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    h.tap(100.0, 24.0, 100);
    h.commit("abc def");
    // The eye.
    h.tap(400.0 - 24.0, 24.0, 400);
    h.frames(2);
    const TEXT: &str = "abc def";
    h.hold(at(TEXT, 1), 24.0, 400);
    h.lift(at(TEXT, 1), 24.0);
    assert_eq!(h.selection(), 0..3, "revealed, a long press selects a word");
    assert_eq!(h.labels(), ["Copy", "Paste", "Select all"], "still no Cut");
    h.app.take_requests();
    h.tap_menu("Copy");
    assert_eq!(copies(&h.app.take_requests()), [("abc".to_owned(), true)]);
    assert_eq!(h.labels(), Vec::<&str>::new());
    assert_eq!(h.text(), "abc def");
}

#[test]
fn cut_copy_paste_round_trip() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    h.app.take_requests();
    h.tap_menu("Copy");
    assert_eq!(
        copies(&h.app.take_requests()),
        [("brave".to_owned(), false)]
    );
    assert_eq!(h.text(), TEXT);

    h.hold(at(TEXT, 14), 24.0, 400);
    h.lift(at(TEXT, 14), 24.0);
    assert_eq!(h.selection(), 12..17);
    h.tap_menu("Cut");
    let requests = h.app.take_requests();
    assert_eq!(copies(&requests), [("world".to_owned(), false)]);
    // The text goes only once the platform has put it on the clipboard, as Android's
    // TextView does: a copy that fails loses nothing.
    assert_eq!(h.text(), TEXT);
    let serial = requests
        .iter()
        .find_map(|r| match r {
            PlatformRequest::Copy { serial, .. } => Some(*serial),
            _ => None,
        })
        .expect("a copy");
    assert!(h.app.confirm_copy(serial));
    assert_eq!(h.text(), "hello brave ");
    assert_eq!(h.selection(), 12..12);

    // Paste at the start, from the caret handle's menu.
    h.tap(at(TEXT, 0), 24.0, 400);
    h.frames(1);
    h.tap(at(TEXT, 0) + 1.0, LINE_BOTTOM + 11.0, 400);
    h.app.take_requests();
    h.tap_menu("Paste");
    assert_eq!(h.app.take_requests(), [PlatformRequest::Paste]);
    assert!(h.app.paste("world"));
    assert_eq!(h.text(), "worldhello brave ");
    assert_eq!(h.selection(), 5..5);
}

#[test]
fn menu_hides_on_edit_and_outside_tap() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    let show = |h: &mut Harness| {
        h.hold(at(TEXT, 8), 24.0, 400);
        h.lift(at(TEXT, 8), 24.0);
        assert_eq!(h.labels().len(), 4);
    };
    show(&mut h);
    h.commit("x");
    h.frames(1);
    assert_eq!(h.labels(), Vec::<&str>::new(), "an edit hides it");

    show(&mut h);
    h.tap(at(TEXT, 2), 24.0, 400);
    assert_eq!(h.selection(), 2..2);
    assert_eq!(h.labels(), Vec::<&str>::new(), "a tap outside it hides it");

    show(&mut h);
    let focus = h.focus;
    h.app.update(move || focus.set(None));
    assert_eq!(h.labels(), Vec::<&str>::new(), "losing the focus hides it");
    assert_eq!(h.handles().len(), 0, "and the handles");
}

#[test]
fn empty_field_shows_its_caret() {
    let mut h = harness(400.0, EditBuffer::new(""), text_field);
    h.tap(100.0, 24.0, 100);
    let [x, y, w, ch] = h.shown_caret();
    assert_eq!((x, w), (PAD_X, 2.0));
    assert!((y - (44.0 - LINE) / 2.0).abs() < 0.01 && (ch - LINE).abs() < 0.01);
    // Its caret handle hangs from it.
    let handles = h.handles();
    assert_eq!(handles.len(), 1);
    assert!((handles[0][1] - LINE_BOTTOM).abs() < 0.01, "{handles:?}");
}

#[test]
fn menu_hides_on_a_press_outside_the_field() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        column((text_field(b), gap(300.0)))
    });
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.labels().len(), 4);
    let field = h.focused();
    assert!(field.is_some());
    // A press on the space below the field, which takes no focus.
    h.tap(200.0, 200.0, 400);
    assert_eq!(h.focused(), field, "the field keeps the focus");
    assert_eq!(h.labels(), Vec::<&str>::new(), "the menu hides");
    assert_eq!(h.selection(), 6..11, "the selection stays");
}

#[test]
fn menu_stays_while_its_button_or_a_handle_is_held() {
    const TEXT: &str = "hello brave world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.hold(at(TEXT, 8), 24.0, 100);
    h.lift(at(TEXT, 8), 24.0);
    let menu = h.menu();
    assert_eq!(menu.len(), 4);
    // A finger down on Copy: the menu stays until the finger lifts and Copy runs.
    let (_, (x, y)) = menu[1];
    h.now += 400;
    h.pointer(PointerPhase::Down, x, y);
    assert_eq!(h.labels().len(), 4, "held on a button");
    h.now += 40;
    h.pointer(PointerPhase::Up, x, y);
    assert_eq!(h.labels(), Vec::<&str>::new(), "the action hides it");

    // Shown again; a finger down on the end handle keeps it too.
    h.hold(at(TEXT, 8), 24.0, 400);
    h.lift(at(TEXT, 8), 24.0);
    assert_eq!(h.labels().len(), 4);
    let mut handles = h.handles();
    handles.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let end = handles[1];
    let (x, y) = (end[0] + end[2] / 2.0, end[1] + end[3] / 2.0);
    h.now += 400;
    h.pointer(PointerPhase::Down, x, y);
    assert_eq!(h.labels().len(), 4, "held on a handle");
    h.now += 40;
    h.pointer(PointerPhase::Up, x, y);
    assert_eq!(h.labels().len(), 4, "a tap on a selection handle leaves it");
}

#[test]
fn menu_keeps_inside_the_window_on_the_right() {
    // A 150 dp field at the window's right edge: the menu is wider than it, so it is
    // centred on the word, and then kept inside the window.
    const TEXT: &str = "hi world";
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                padding: Edges {
                    start: 250.0,
                    ..Edges::ZERO
                },
                ..LayoutStyle::default()
            });
            let field = text_field(b).build(cx);
            cx.set_children(e, &[field]);
            e
        }
    });
    let x = 250.0 + at(TEXT, 6);
    h.hold(x, 24.0, 100);
    h.lift(x, 24.0);
    assert_eq!(h.selection(), 3..8);
    let [left, _, width, _] = h.menu_box();
    assert!(width > 150.0, "wider than the field: {width}");
    assert!(left + width <= 400.0 + 0.01, "{left} + {width}");
    assert!(left >= 0.0, "{left}");
}

#[test]
fn handles_do_not_show_a_frame_at_the_old_place() {
    let mut h = harness(400.0, EditBuffer::new("hello world"), text_field);
    h.tap(at("hello world", 2), 24.0, 100);
    h.frames(1);
    let old = h.handles();
    assert_eq!(old.len(), 1);
    // A second tap, past the double-tap time, moves the caret: the first frame after it
    // was painted with the old geometry, so it shows no handle rather than the old one.
    h.now += 1_000;
    h.pointer(PointerPhase::Down, at("hello world", 9), 24.0);
    h.now += 40;
    h.pointer(PointerPhase::Up, at("hello world", 9), 24.0);
    assert_eq!(h.selection(), 9..9);
    let first = h.handles();
    assert!(
        first.iter().all(|b| (b[0] - old[0][0]).abs() > 1.0),
        "no handle at the old place: {first:?}"
    );
    let next = h.handles();
    assert_eq!(next.len(), 1);
    assert!(
        (next[0][0] + HANDLE / 2.0 - (at("hello world", 9) + 1.0)).abs() < 0.01,
        "{next:?}"
    );
}

// ---- handles ----

#[test]
fn caret_handle_hides_after_4s() {
    let mut h = harness(400.0, EditBuffer::new("hello"), text_field);
    assert_eq!(h.handles().len(), 0, "none before a touch");
    h.tap(at("hello", 2), 24.0, 100);
    let up = h.now - 16;
    h.frames(1);
    let handles = h.handles();
    assert_eq!(handles.len(), 1, "one caret handle after a tap");
    let [x, y, ..] = handles[0];
    assert!(
        (x + HANDLE / 2.0 - (at("hello", 2) + 1.0)).abs() < 0.01 && (y - LINE_BOTTOM).abs() < 0.01,
        "centred under the caret: {:?}",
        handles[0]
    );
    let at_time = |h: &mut Harness, t: i64| {
        h.now = t - 16;
        h.handles().len()
    };
    assert_eq!(at_time(&mut h, up + 3_990), 1);
    assert_eq!(at_time(&mut h, up + 4_000), 0, "gone 4 s after the touch");

    // A touch shows it again, and an edit keeps it 4 s longer.
    h.tap(at("hello", 5), 24.0, 1_000);
    let up = h.now - 16;
    assert_eq!(at_time(&mut h, up + 2_000), 1);
    // The keyboard's edit has no time of its own: its timer counts from the next frame.
    h.commit("!");
    h.frames(1);
    let edited = h.now;
    assert_eq!(
        at_time(&mut h, edited + 3_990),
        1,
        "the edit restarted the 4 s"
    );
    assert_eq!(at_time(&mut h, edited + 4_000), 0);
}

#[test]
fn no_caret_handle_where_the_platform_has_none() {
    let mut h = harness(400.0, EditBuffer::new("hello world"), text_field);
    h.app.set_caret_handle(false);
    h.tap(at("hello world", 2), 24.0, 100);
    h.frames(1);
    assert_eq!(h.selection(), 2..2, "the tap still places the caret");
    assert_eq!(h.handles().len(), 0, "a plain caret has no handle");
    // A long press past the text places the caret and shows the menu, and no handle.
    h.hold(300.0, 24.0, 1_000);
    h.lift(300.0, 24.0);
    assert_eq!(h.labels().len(), 2, "Paste and Select all");
    assert_eq!(h.handles().len(), 0, "nor with the menu");
    // A selection keeps its two.
    h.hold(at("hello world", 2), 24.0, 2_000);
    h.lift(at("hello world", 2), 24.0);
    assert_eq!(h.selection(), 0..5);
    assert_eq!(h.handles().len(), 2);
}

#[test]
fn handles_paint_above_a_later_sibling() {
    let danger = default_theme(false).colors.danger;
    let mut h = harness(400.0, EditBuffer::new("hello"), move |b| {
        let below = move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(e, move || {
                framebind_core::Visual::default().background(danger)
            });
            e
        };
        column((text_field(b), below))
    });
    h.tap(at("hello", 2), 24.0, 100);
    h.frames(1);
    let frame = h.scene();
    let quads = &testing::instances(&frame.scene).quads;
    let primary = to_linear_premul(default_theme(false).colors.primary);
    let side = HANDLE * SCALE;
    let handle = quads
        .iter()
        .position(|q| q.fill == primary && (q.bounds[2] - side).abs() < 0.01)
        .expect("the caret handle");
    let sibling = quads
        .iter()
        .position(|q| q.fill == to_linear_premul(danger))
        .expect("the box below the field");
    assert!(handle > sibling, "the handle paints after the later box");
    let bottom = (quads[handle].bounds[1] + quads[handle].bounds[3]) / SCALE;
    assert!(bottom > 44.0, "it hangs over the box: {bottom}");
}

// ---- accessibility ----

use accesskit::{Action, NodeId, Role, Toggled};
use framebind_core::{Scope, create_scope};

use super::accessibility::{
    act, all, labelled, name_and_placeholder, only, shown, summary, tree, words,
};

#[test]
fn field_is_labelled_by_its_placeholder() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        text_field(b).placeholder("Email")
    });
    let u = tree(&mut h.app);
    let (id, field) = only(&u, Role::TextInput);
    assert_eq!(
        (field.label(), field.placeholder(), field.value()),
        (Some("Email"), Some("Email"), Some(""))
    );
    // As a platform adapter reads it: the name, and the placeholder while it shows.
    assert_eq!(
        name_and_placeholder(&u, id),
        (Some("Email".into()), Some("Email".into()))
    );
    // The placeholder text is the label already: it has no node of its own.
    assert!(all(&u, Role::Label).is_empty(), "{:?}", summary(&u));

    fill(&mut h, "a@b.c");
    let u = tree(&mut h.app);
    let (id, field) = only(&u, Role::TextInput);
    assert_eq!(
        (field.label(), field.value()),
        (Some("Email"), Some("a@b.c"))
    );
    // Typed in, the field keeps its name; the placeholder no longer shows.
    assert_eq!(name_and_placeholder(&u, id), (Some("Email".into()), None));
    assert!(all(&u, Role::Label).is_empty(), "{:?}", summary(&u));

    // Emptied again, the placeholder shows again and is still not a node of its own.
    let b = h.buffer;
    h.app.update(move || b.update(|b| b.select_all()));
    h.app.update(move || b.update(|b| b.insert("")));
    h.frames(1);
    let u = tree(&mut h.app);
    assert_eq!(only(&u, Role::TextInput).1.value(), Some(""));
    assert!(all(&u, Role::Label).is_empty(), "{:?}", summary(&u));
}

#[test]
fn field_click_focuses_with_caret_at_end() {
    let mut h = harness(400.0, EditBuffer::new("hello world"), text_field);
    let b = h.buffer;
    h.app.update(move || b.update(|b| b.set_caret(0)));
    h.frames(1);
    let field = only(&tree(&mut h.app), Role::TextInput).0;
    assert!(act(&mut h.app, field, Action::Click));
    assert_eq!(h.focused(), h.field.get(), "the field takes the focus");
    assert_eq!(h.selection(), 11..11, "the caret at the end");
    assert_eq!(started(&h.app.take_requests()), [InputKind::Text]);

    // On the field that has the focus, a click shows the keyboard again and keeps the
    // caret the service moved (by character, say).
    h.app.update(move || b.update(|b| b.set_caret(3)));
    h.frames(1);
    let field = only(&tree(&mut h.app), Role::TextInput).0;
    assert!(act(&mut h.app, field, Action::Click));
    assert_eq!(h.selection(), 3..3);
    let requests = h.app.take_requests();
    assert!(
        requests.contains(&PlatformRequest::ShowKeyboard),
        "{requests:?}"
    );
    assert_eq!(started(&requests), [], "no restart: {requests:?}");
}

/// Puts `text` in the field's buffer.
fn fill(h: &mut Harness, text: &'static str) {
    let b = h.buffer;
    h.app.update(move || b.update(|b| b.insert(text)));
    h.frames(1);
}

#[test]
fn secret_field_eye_is_a_toggle() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    fill(&mut h, "abc");
    let u = tree(&mut h.app);
    let (eye, node) = labelled(&u, Role::Button, "Show password");
    assert_eq!(node.toggled(), Some(Toggled::False));
    assert_eq!(only(&u, Role::PasswordInput).1.value(), Some("•••"));
    assert!(all(&u, Role::TextInput).is_empty());
    // The eye's own text ("Show") is not read beside its label.
    let read: Vec<&str> = words(&u).into_iter().filter(|w| *w != "•••").collect();
    assert_eq!(read, ["Show password"]);

    // The label stays; the toggle says it is on ("Show password, checked").
    assert!(act(&mut h.app, eye, Action::Click));
    h.frames(1);
    let u = tree(&mut h.app);
    let (_, node) = labelled(&u, Role::Button, "Show password");
    assert_eq!(node.toggled(), Some(Toggled::True));
    assert_eq!(only(&u, Role::TextInput).1.value(), Some("abc"));
    assert!(all(&u, Role::PasswordInput).is_empty());
    // Its text changed to "Hide", and is still not read beside the label.
    let read: Vec<&str> = words(&u).into_iter().filter(|w| *w != "abc").collect();
    assert_eq!(read, ["Show password"]);
}

/// The secret field's node in the tree, and whether it is masked: then it is a password
/// input of bullets and the eye is off; else a text input with its text and the eye on.
fn secret_node(h: &mut Harness) -> (NodeId, bool) {
    let u = tree(&mut h.app);
    let passwords = all(&u, Role::PasswordInput);
    let (_, eye) = labelled(&u, Role::Button, "Show password");
    let off = eye.toggled() == Some(Toggled::False);
    let text = words(&u).contains(&"abc");
    assert_eq!(passwords.len() == 1, off, "{:?}", summary(&u));
    assert_eq!(off, !text, "{:?}", summary(&u));
    if off {
        assert_eq!(passwords[0].1.value(), Some("•••"));
        (passwords[0].0, true)
    } else {
        let field = all(&u, Role::TextInput)
            .into_iter()
            .find(|(_, n)| n.value() == Some("abc"))
            .expect("the shown secret");
        (field.0, false)
    }
}

fn masked(h: &mut Harness) -> bool {
    secret_node(h).1
}

/// Checks the secret was masked again: a password input with a new id, and the id it
/// had while shown gone from the tree.
fn remasked(h: &mut Harness, shown: NodeId) {
    let (id, masked) = secret_node(h);
    assert!(masked, "masked again");
    assert_ne!(id, shown, "a fresh id");
    let u = tree(&mut h.app);
    assert!(
        u.nodes.iter().all(|(n, _)| *n != shown),
        "{:?}",
        summary(&u)
    );
}

/// Reveals the secret through the eye, as a service clicks it. Returns the shown node.
fn click_eye(h: &mut Harness) -> NodeId {
    let u = tree(&mut h.app);
    let eye = labelled(&u, Role::Button, "Show password").0;
    assert!(act(&mut h.app, eye, Action::Click));
    h.frames(1);
    let (id, masked) = secret_node(h);
    assert!(!masked, "revealed");
    id
}

#[test]
fn revealed_secret_masks_on_focus_loss_and_background() {
    let mut h = harness(400.0, EditBuffer::new_secret(), |b| {
        column((secret_field(b), text_field(signal(EditBuffer::new("x")))))
    });
    fill(&mut h, "abc");
    // Focus the secret, and reveal it.
    h.tap(100.0, 24.0, 100);
    assert!(masked(&mut h));
    let shown = click_eye(&mut h);

    // The focus moving to the eye stays within the field: still revealed.
    let u = tree(&mut h.app);
    let eye = labelled(&u, Role::Button, "Show password").0;
    assert!(act(&mut h.app, eye, Action::Focus));
    h.frames(1);
    assert!(!masked(&mut h));

    // Focusing the other field masks it.
    h.tap(100.0, 72.0, 1_000);
    remasked(&mut h, shown);

    // Revealed again, then the app goes to the background.
    let shown = click_eye(&mut h);
    h.app.set_foreground(false);
    h.frames(1);
    remasked(&mut h, shown);
    // Coming back does not reveal it.
    h.app.set_foreground(true);
    h.frames(1);
    assert!(masked(&mut h));
}

#[test]
fn eye_takes_the_focus_when_nothing_has_it() {
    let mut h = harness(400.0, EditBuffer::new_secret(), |b| {
        column((secret_field(b), text_field(signal(EditBuffer::new("x")))))
    });
    fill(&mut h, "abc");
    assert_eq!(h.focused(), None);
    let shown = click_eye(&mut h);
    // The focus is on the eye now (the tree's focus is its node), so leaving it masks.
    let u = tree(&mut h.app);
    assert!(h.focused().is_some());
    assert_eq!(u.focus, labelled(&u, Role::Button, "Show password").0);
    h.tap(100.0, 72.0, 1_000);
    remasked(&mut h, shown);
}

#[test]
fn revealed_secret_masks_when_pressed_elsewhere() {
    let signed = Rc::new(Cell::new(0));
    let s = signed.clone();
    let mut h = harness(400.0, EditBuffer::new_secret(), move |b| {
        column((
            secret_field(b),
            crate::button(|| "Sign in".to_string()).on_tap(move || s.set(s.get() + 1)),
            crate::button(|| "Other".to_string()).on_tap(|| {}),
        ))
    });
    fill(&mut h, "abc");
    h.tap(100.0, 24.0, 100);

    // A tap on another button masks it (the field keeps the focus: buttons take none).
    let shown = click_eye(&mut h);
    h.tap(200.0, 72.0, 1_000);
    assert_eq!(signed.get(), 1);
    assert!(h.focused().is_some(), "the field keeps the focus");
    remasked(&mut h, shown);

    // The field's own menu is part of it: Copy keeps it shown, and copies.
    click_eye(&mut h);
    h.hold(at("abc", 1), 24.0, 1_000);
    h.lift(at("abc", 1), 24.0);
    assert_eq!(h.selection(), 0..3);
    h.app.take_requests();
    h.tap_menu("Copy");
    assert_eq!(copies(&h.app.take_requests()), [("abc".to_owned(), true)]);
    assert!(!masked(&mut h), "still shown");

    // A service's click on another button masks it too.
    let shown = secret_node(&mut h).0;
    let u = tree(&mut h.app);
    let other = labelled(&u, Role::Button, "Other").0;
    assert!(act(&mut h.app, other, Action::Click));
    h.frames(1);
    remasked(&mut h, shown);
}

#[test]
fn keyboard_moves_mask_a_revealed_secret() {
    let signed = Rc::new(Cell::new(0));
    let s = signed.clone();
    let mut h = harness(400.0, EditBuffer::new_secret(), move |b| {
        column((
            secret_field(b),
            crate::button(|| "Sign in".to_string()).on_tap(move || s.set(s.get() + 1)),
        ))
    });
    fill(&mut h, "abc");
    h.tap(100.0, 24.0, 100);
    // Tab reaches the eye (part of the field: nothing masks), and Enter shows the secret.
    assert!(h.app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(h.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    h.frames(1);
    let (shown, masked_now) = secret_node(&mut h);
    assert!(!masked_now, "revealed from the keyboard");
    // Tab on to the button: the focus left the field, so it masks again.
    assert!(h.app.key_event(KeyEvent::new(Key::Tab, NONE)));
    h.frames(1);
    remasked(&mut h, shown);
    // Enter presses the button, as a tap does.
    assert!(h.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(signed.get(), 1);
    assert!(masked(&mut h));
}

#[test]
fn tab_passes_over_the_fields_menu() {
    const TEXT: &str = "abc def";
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        column((
            text_field(b),
            crate::button(|| "Next".to_string()).on_tap(|| {}),
        ))
    });
    h.hold(at(TEXT, 1), 24.0, 100);
    h.lift(at(TEXT, 1), 24.0);
    assert!(!h.labels().is_empty(), "the menu shows");
    // Its buttons are the field's floating tools: the focus goes on past them.
    assert!(h.app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let u = tree(&mut h.app);
    assert_eq!(
        u.focus,
        labelled(&u, Role::Button, "Next").0,
        "{:?}",
        summary(&u)
    );
    h.frames(1);
    assert!(h.labels().is_empty(), "and it hides with the focus gone");
}

#[test]
fn revealed_secret_masks_on_navigator_push() {
    type Parts = (
        Signal<EditBuffer>,
        Signal<Option<ElementId>>,
        crate::Navigator,
    );
    let built: Rc<Cell<Option<Parts>>> = Rc::default();
    let b = built.clone();
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new_secret());
        let (nav, view) = crate::navigator(move |_| secret_field(buffer));
        let b = b.clone();
        move |cx: &mut BuildCx| {
            b.set(Some((buffer, cx.env().focus, nav)));
            view.build(cx)
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (buffer, focus, nav) = built.get().expect("built");
    let mut h = Harness {
        app,
        buffer,
        focus,
        field: Slot::default(),
        now: 0,
    };
    fill(&mut h, "abc");
    let shown = click_eye(&mut h);
    assert!(h.focused().is_some(), "the eye has the focus");

    h.app
        .update(move || nav.push(|| crate::text(|| "Next".to_string())));
    assert_eq!(h.focused(), None, "a push clears the focus");
    h.frames(60);
    // Back on the first screen, the secret is masked.
    assert!(h.app.update(move || nav.pop()));
    h.frames(60);
    remasked(&mut h, shown);
}

/// An app driven with its own clock in ms, for [`field_over_a_dead_buffer_survives`].
struct Clocked {
    app: App,
    now: i64,
}

impl Clocked {
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += 16;
            self.app.frame(self.now * MS);
        }
    }

    /// A tap at (`x`, `y`) dp, at `at` ms.
    fn tap(&mut self, x: f32, y: f32, at: i64) {
        for (phase, t) in [(PointerPhase::Down, at), (PointerPhase::Up, at + 40)] {
            self.app
                .pointer(PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, t * MS));
        }
    }

    /// A long press at (`x`, `y`) dp from `at` ms, held 600 ms, then two frames.
    fn long_press(&mut self, x: f32, y: f32, at: i64) {
        let (x, y) = (x * SCALE, y * SCALE);
        self.app
            .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, at * MS));
        self.app.frame((at + 600) * MS);
        self.app.pointer(PointerEvent::touch(
            PointerPhase::Up,
            0,
            x,
            y,
            (at + 650) * MS,
        ));
        self.now = at + 650;
        self.frames(2);
    }
}

/// A column of a plain field and a secret field whose buffers live in a scope of their own,
/// and a third field; the buffers' scope and the focus.
fn fields_over_a_scope() -> (App, Scope, Signal<Option<ElementId>>) {
    type Parts = (Scope, Signal<Option<ElementId>>);
    let built: Rc<Cell<Option<Parts>>> = Rc::default();
    let b = built.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // The buffers live in a scope of their own, disposed while the fields live.
            let scope = create_scope(Scope::current());
            let (plain, secret) = scope.run(|| {
                (
                    signal(EditBuffer::new("hello")),
                    signal(EditBuffer::new_secret()),
                )
            });
            b.set(Some((scope, cx.env().focus)));
            column((
                text_field(plain).placeholder("Name"),
                secret_field(secret),
                text_field(signal(EditBuffer::new("other"))),
            ))
            .build(cx)
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (scope, focus) = built.get().expect("built");
    (app, scope, focus)
}

#[test]
fn field_over_a_dead_buffer_survives() {
    let (app, scope, focus) = fields_over_a_scope();
    let mut c = Clocked { app, now: 0 };
    // Focus the first field and show its handle and menu (a long press selects a word).
    c.tap(50.0, 24.0, 100);
    c.long_press(40.0, 24.0, 1_000);

    c.app.update(move || scope.dispose());
    c.frames(2);
    // The focus moves away, and back, and everything a field does runs over the dead
    // buffer: taps, a long press, the menu, the eye, the keyboard, a service's click.
    c.app.update(move || focus.set(None));
    c.frames(70);
    c.tap(50.0, 24.0, 3_000);
    c.tap(50.0, 72.0, 4_000);
    c.tap(400.0 - 24.0, 72.0, 5_000);
    c.long_press(40.0, 72.0, 6_000);
    edit_and_click_everything(&mut c);
    c.app.update(move || focus.set(None));
    c.frames(70);
    tree(&mut c.app);
}

/// The menu's four actions, a keyboard commit and Enter, then a service's click on every
/// button and field, each followed by a frame.
fn edit_and_click_everything(c: &mut Clocked) {
    for m in [
        MenuAction::SelectAll,
        MenuAction::Copy,
        MenuAction::Cut,
        MenuAction::Paste,
    ] {
        c.app.ime_edit(ImeEdit::Menu(m));
    }
    c.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    });
    c.app.key_event(KeyEvent::new(Key::Enter, NONE));
    let u = tree(&mut c.app);
    for (id, _) in all(&u, Role::Button)
        .into_iter()
        .chain(all(&u, Role::TextInput))
        .chain(all(&u, Role::PasswordInput))
    {
        act(&mut c.app, id, Action::Click);
        c.frames(1);
    }
}

#[test]
fn menu_at_a_scroll_edge_goes_below_inside_it() {
    // The field sits at the top edge of a scroll view 200 dp down the window. The scroll
    // view cuts its on-top tools, so the menu, with no room above inside it, goes below
    // the text; the user then scrolls the field 10 dp under that edge, and the menu
    // stays inside the scroll view, shown and in the tree.
    let offset: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = offset.clone();
    let mut h = harness(400.0, EditBuffer::new("hello"), move |b| {
        let s = signal(0.0_f32);
        o.set(Some(s));
        column((
            gap(200.0),
            scroll_view((text_field(b), gap(1_000.0)))
                .offset(s)
                .extent(400.0),
        ))
    });
    let offset = offset.get().expect("built");
    h.hold(at("hello", 2), 224.0, 100);
    h.lift(at("hello", 2), 224.0);
    assert_eq!(h.selection(), 0..5);
    h.app.update(move || offset.set(10.0));
    h.frames(2);
    let [_, top, _, height] = h.menu_box();
    assert!(top > 200.0, "inside the scroll view: {top}");
    assert!(
        top + height < 600.0,
        "inside the scroll view: {}",
        top + height
    );

    let u = tree(&mut h.app);
    let shown = shown(&u);
    let buttons: Vec<Option<&str>> = shown
        .iter()
        .filter(|(role, _)| *role == Role::Button)
        .map(|(_, label)| label.as_deref())
        .collect();
    // The menu's buttons, each with its label; the handles are not read.
    assert_eq!(
        buttons,
        [Some("Cut"), Some("Copy"), Some("Paste")],
        "{shown:?}"
    );
    // Nothing else takes a click but the field: a handle left in the tree would.
    let clickable = u
        .nodes
        .iter()
        .filter(|(_, n)| n.supports_action(Action::Click))
        .count();
    assert_eq!(clickable, 4, "{:?}", summary(&u));
}

/// The menu keeps inside what shows of a short, narrow scroll view: with no room above
/// or below the text inside it, it sits at its top; and its sides hold it in, not just
/// the window's.
#[test]
fn menu_keeps_inside_a_short_narrow_scroller() {
    // The scroll view: x 150..390, y 200..300 dp. The field inside it is 80 dp wide,
    // narrower than the menu.
    let mut h = harness(400.0, EditBuffer::new("hello"), move |b| {
        let padded = move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                direction: framebind_core::Direction::Column,
                padding: Edges {
                    start: 150.0,
                    end: 10.0,
                    top: 0.0,
                    bottom: 0.0,
                },
                ..LayoutStyle::default()
            });
            let narrow = move |cx: &mut BuildCx| {
                let n = cx.element();
                cx.bind_layout(n, || LayoutStyle {
                    direction: framebind_core::Direction::Column,
                    padding: Edges {
                        start: 0.0,
                        end: 160.0,
                        top: 0.0,
                        bottom: 0.0,
                    },
                    shrink: 0.0,
                    ..LayoutStyle::default()
                });
                let field = text_field(b).build(cx);
                cx.set_children(n, &[field]);
                n
            };
            let view = scroll_view((narrow, gap(1_000.0))).extent(100.0).build(cx);
            cx.set_children(e, &[view]);
            e
        };
        column((gap(200.0), padded))
    });
    h.hold(150.0 + at("hello", 2), 224.0, 100);
    h.lift(150.0 + at("hello", 2), 224.0);
    assert_eq!(h.selection(), 0..5);
    let [x, y, w, height] = h.menu_box();
    assert!(w > 80.0, "wider than the field: {w}");
    assert!(
        y >= 200.0 && y + height <= 300.0,
        "inside it top to bottom: {y}, {height}"
    );
    assert!(
        x >= 150.0 && x + w <= 390.0,
        "inside it side to side: {x}, {w}"
    );
}

/// A scroller drawn partly above the window: the menu's room above the text counts from
/// the window's top, not the scroller's, so it goes below the text and stays on screen.
#[test]
fn menu_stays_on_screen_under_a_scroller_above_the_window() {
    // The scroll view is laid out 50 dp down and drawn 150 dp higher (y -100..300); the
    // field 110 dp down it shows at 10..58.
    let mut h = harness(400.0, EditBuffer::new("hello"), move |b| {
        let shifted = move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_transform(e, || framebind_core::Transform::translate(0.0, -150.0));
            let view = scroll_view((gap(110.0), text_field(b), gap(1_000.0)))
                .extent(400.0)
                .build(cx);
            cx.set_children(e, &[view]);
            e
        };
        column((gap(50.0), shifted))
    });
    let line_y = 10.0 + PAD_Y + LINE / 2.0;
    h.hold(at("hello", 2), line_y, 100);
    h.lift(at("hello", 2), line_y);
    assert_eq!(h.selection(), 0..5);
    let [_, top, _, _] = h.menu_box();
    assert!(top >= 0.0, "on screen: {top}");
}

/// A real field's handle that crosses its scroll view's edge is cut there: painted with
/// the scroll view's box as its clip, and not hit past it.
#[test]
fn handle_across_a_scroll_edge_is_cut() {
    // The scroll view: y 200..600 dp. The field's line ends 7 dp above its bottom edge, so
    // the end handle under it hangs across that edge.
    let mut h = harness(400.0, EditBuffer::new("hello"), move |b| {
        column((
            gap(200.0),
            scroll_view((gap(360.0), text_field(b), gap(1_000.0))).extent(400.0),
        ))
    });
    let line_y = 200.0 + 360.0 + PAD_Y + LINE / 2.0;
    h.hold(at("hello", 2), line_y, 100);
    h.lift(at("hello", 2), line_y);
    assert_eq!(h.selection(), 0..5);
    let handles = h.handles();
    assert_eq!(handles.len(), 2, "{handles:?}");
    let end = handles[1];
    assert!(
        end[1] < 600.0 && end[1] + end[3] > 600.0,
        "across the edge: {end:?}"
    );
    // Painted cut at the scroll view's box (physical px).
    let primary = to_linear_premul(default_theme(false).colors.primary);
    let frame = h.scene();
    let clips: Vec<[f32; 4]> = testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == primary && (q.bounds[2] - HANDLE * SCALE).abs() < 0.01)
        .map(|q| q.clip)
        .collect();
    assert_eq!(clips.len(), 2);
    let view = [0.0, 200.0 * SCALE, 400.0 * SCALE, 400.0 * SCALE];
    assert!(clips.iter().all(|c| *c == view), "{clips:?}");
    // Past the edge the handle is not there: a drag from its part below the edge leaves
    // the selection alone, while one from its part above the edge moves its end.
    let cx = end[0] + end[2] / 2.0;
    h.drag((cx, 605.0), (cx + 60.0, 560.0));
    assert_eq!(h.selection(), 0..5, "nothing hit past the edge");
    h.drag((cx, 596.0), (at("hello", 3), 596.0));
    assert_ne!(h.selection(), 0..5, "the part inside is the handle");
}

mod autofill;
mod filter;
mod menu_keys;
mod pointer_kinds;
mod scaled;
mod secondary_click;
mod secondary_press;
mod secret_buffer;
