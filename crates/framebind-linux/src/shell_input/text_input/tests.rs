//! The input method's text input through the driver to an app with two fields: what its events
//! do to the field, what the host sends of the field, a secret's secure entry, and the wipe of
//! the text it takes.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::image::Zeroizing;
use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, ElementId, EnterAction, InputConfig, InputKind,
    LayoutStyle, Rgba, Signal, TextInputConfig, effect, signal,
};
use framebind_host::AppConfig;
use framebind_host::testing::heap;
use framebind_test::free_spy::watch;
use framebind_text::{EditBuffer, TextStyle};

use super::*;
use crate::shell_input::keyboard::KeyboardEvents;
use crate::test_support::{Fixture, fixture_of};
use crate::wayland::keyboard::KeyboardSignal;
use crate::wayland::keyboard::fake::{
    CODE_A, CODE_ACUTE, CODE_CONTROL, CODE_SHIFT, FakeCompose, FakeLayout,
};
use crate::wayland::text_input::{hint, purpose};
use framebind_host::driver::testing::FRAME_NS;

const INK: Rgba = Rgba(20, 20, 20, 255);
const PRESSED: u32 = 1;
const RELEASED: u32 = 0;
const T: i64 = FRAME_NS * 300;

/// A marker no other test text holds: what the wipe tests look for in freed blocks.
const MARKER: &str = "imemarkertextLX";

#[derive(Clone, Copy)]
struct Field {
    id: ElementId,
    buffer: Signal<EditBuffer>,
    config: Signal<InputConfig>,
}

type Hop = fn(&EditBuffer) -> bool;

#[derive(Clone, Copy)]
struct Form {
    first: Field,
    second: Field,
    focus: Signal<Option<ElementId>>,
    /// When the app moves its focus from the first field to the second, from the first's buffer.
    /// Never, until a test sets it.
    hop: Signal<Option<Hop>>,
}

/// A window with a plain field and a secret one, the text input entered and the plain field
/// focused: its enable taken.
struct Window {
    fixture: Fixture,
    form: Form,
}

fn field(cx: &mut BuildCx, buffer: EditBuffer) -> Field {
    let buffer = signal(buffer);
    let config = signal(InputConfig::new(
        InputKind::Text,
        EnterAction::Done,
        true,
        Capitalize::None,
    ));
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(id, || LayoutStyle {
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        id,
        buffer,
        move || config.get().kind == InputKind::Secret { revealed: false },
        || true,
        || EditColors::new(INK, INK, INK),
    );
    cx.text_input(
        id,
        TextInputConfig::new(editable, buffer, move || config.get()),
    );
    Field { id, buffer, config }
}

fn window() -> Window {
    let form: Rc<Cell<Option<Form>>> = Rc::default();
    let kept = Rc::clone(&form);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // The second field is a secret buffer under a plain config.
            let first = field(cx, EditBuffer::new(""));
            let second = field(cx, EditBuffer::new_secret());
            cx.set_children(root, &[first.id, second.id]);
            let focus = cx.env().focus;
            let hop = signal(None::<Hop>);
            effect(move || {
                if hop.get().is_some_and(|when| first.buffer.with(when)) {
                    focus.set(Some(second.id));
                }
            });
            kept.set(Some(Form {
                first,
                second,
                focus,
                hop,
            }));
            root
        }
    });
    let mut window = Window {
        fixture: fixture_of(config),
        form: form.get().expect("the root was built"),
    };
    // The enter's `disable` (no field yet) is replaced by the focus's `enable` before it is sent.
    window.send(TextInputSignal::Enter);
    window.focus(Some(window.form.first));
    let enable = window.out().expect("the enable");
    assert_eq!(enable.enable, Some(true));
    window
}

impl Window {
    fn send(&mut self, signal: TextInputSignal) -> NextWake {
        self.fixture.driver.text_input(signal, T)
    }

    fn out(&mut self) -> Option<Outgoing> {
        self.fixture.driver.text_input_requests()
    }

    /// The input method's `done` with the count of commits sent so far.
    fn done(&mut self, serial: u32) {
        self.send(TextInputSignal::Done { serial });
    }

    fn commit(&mut self, text: &str) {
        self.send(TextInputSignal::Commit {
            text: Zeroizing::new(text.as_bytes().to_vec()),
        });
    }

    fn preedit(&mut self, text: &str, cursor_begin: i32, cursor_end: i32) {
        self.send(TextInputSignal::Preedit {
            text: Zeroizing::new(text.as_bytes().to_vec()),
            cursor_begin,
            cursor_end,
        });
    }

    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.fixture.driver.input(false, T);
    }

    fn focus(&mut self, field: Option<Field>) {
        let focus = self.form.focus;
        self.app(|| focus.set(field.map(|f| f.id)));
    }

    fn make_secret(&mut self) {
        let config = self.form.first.config;
        let kind = InputKind::Secret { revealed: false };
        self.app(|| config.set(config.get_untracked().with_kind(kind)));
    }

    /// The first field's text, whether some of it composes, and the focused field's selection
    /// in UTF-16 units.
    fn first(&mut self) -> (String, bool, (usize, usize)) {
        let buffer = self.form.first.buffer;
        let app = self.fixture.driver.core.app_mut();
        let (text, composing) =
            app.update(|| buffer.with(|b| (b.text().to_owned(), b.composing().is_some())));
        let selection = app
            .ime_selection()
            .map_or((0, 0), |(s, _)| (s.start, s.end));
        (text, composing, selection)
    }

    /// Draws the frames the driver asks for after `next`.
    fn settle(&mut self, next: NextWake) {
        self.fixture.settle(next, T + FRAME_NS);
    }

    fn key(&mut self, code: u32) {
        let driver = &mut self.fixture.driver;
        driver.key_layout(Box::new(FakeLayout::default()), T);
        driver.compose_keys(Box::new(FakeCompose(Rc::default())));
        driver.keyboard(KeyboardSignal::Enter, T);
        for state in [PRESSED, RELEASED] {
            driver.keyboard(KeyboardSignal::Key { code, state }, T);
        }
    }
}

fn surrounding_of(out: &Outgoing) -> Option<(&str, i32, i32)> {
    let sent = out.surrounding.as_ref()?;
    Some((sent.text.as_str(), sent.cursor, sent.anchor))
}

#[test]
fn an_edit_round_trip_reaches_the_field() {
    let mut window = window();
    window.commit("hello");
    window.done(1);
    assert_eq!(window.first(), ("hello".into(), false, (5, 5)));
    let out = window.out().expect("the field's new state");
    assert_eq!(surrounding_of(&out), Some(("hello", 5, 5)));
    assert!(!out.cause_other, "the input method made it");
    assert!(out.rectangle.is_some_and(|[_, _, w, h]| w >= 0 && h > 0));
    assert!(out.enable.is_none() && out.commit);
}

#[test]
fn the_enable_carries_the_fields_state() {
    let mut window = window();
    window.commit("ab");
    window.done(1);
    window.out();
    window.focus(Some(window.form.second));
    window.focus(Some(window.form.first));
    let out = window.out().expect("the enable");
    assert_eq!(out.enable, Some(true));
    let content = out.content.expect("a content type");
    assert_eq!(content.purpose, purpose::NORMAL);
    assert_eq!(content.hint, hint::COMPLETION | hint::SPELLCHECK);
    assert_eq!(surrounding_of(&out), Some(("ab", 2, 2)));
    assert!(out.rectangle.is_some());
}

#[test]
fn a_done_that_moves_the_focus_stops_at_its_field() {
    let mut window = window();
    let (hop, second) = (window.form.hop, window.form.second.buffer);
    window.app(|| hop.set(Some(|first| !first.text().is_empty())));
    // One `done` with both, as a Hangul input method sends them: the commit moves the focus.
    window.commit("k");
    window.preedit("a", 1, 1);
    window.done(1);
    assert_eq!(window.first().0, "k");
    let app = window.fixture.driver.core.app_mut();
    let (text, composing) =
        app.update(|| second.with(|b| (b.text().to_owned(), b.composing().is_some())));
    assert_eq!(
        (text.as_str(), composing),
        ("", false),
        "none of it in the secret"
    );
    let out = window.out().expect("the secret's disable");
    assert_eq!(out.enable, Some(false));
}

#[test]
fn a_preedit_becomes_compose() {
    let mut window = window();
    // The cursor after "か", three bytes.
    window.preedit("かな", 3, 3);
    window.done(1);
    assert_eq!(window.first(), ("かな".into(), true, (1, 1)));
    window.preedit("かなに", -1, -1);
    window.done(1);
    assert_eq!(window.first(), ("かなに".into(), true, (3, 3)));
    window.commit("仮名");
    window.done(1);
    assert_eq!(window.first(), ("仮名".into(), false, (2, 2)));
}

#[test]
fn the_surrounding_text_leaves_the_preedit_out() {
    let mut window = window();
    window.commit("ab");
    window.done(1);
    window.out();
    window.preedit("かな", -1, -1);
    window.done(2);
    let out = window.out().expect("the new state");
    assert_eq!(surrounding_of(&out), Some(("ab", 2, 2)));
}

#[test]
fn delete_surrounding_counts_in_utf8_bytes() {
    let mut window = window();
    window.commit("a\u{e9}\u{1F600}b");
    window.done(1);
    // The caret before "b": units 1, 1, 2.
    window
        .fixture
        .driver
        .core
        .ime_edit(ImeEdit::SetSelection { start: 4, end: 4 });
    window.app(|| {});
    // U+1F600 is 4 bytes and 2 units; "b" after the caret is 1.
    window.send(TextInputSignal::Delete {
        before: 4,
        after: 1,
    });
    window.done(1);
    assert_eq!(window.first(), ("a\u{e9}".into(), false, (2, 2)));
}

#[test]
fn a_delete_inside_a_code_point_is_refused() {
    let mut window = window();
    window.commit("a\u{1F600}");
    window.done(1);
    for (before, after) in [(3, 0), (2, 0), (0, 1), (7, 0)] {
        window.send(TextInputSignal::Delete { before, after });
        // A commit in the same `done` is dropped with it.
        window.commit("x");
        window.done(1);
        assert_eq!(window.first().0, "a\u{1F600}", "{before}, {after}");
    }
    let over = u32::try_from(MAX_SURROUNDING_BYTES + 1).expect("small");
    window.send(TextInputSignal::Delete {
        before: over,
        after: 0,
    });
    window.done(1);
    assert_eq!(window.first().0, "a\u{1F600}");
}

#[test]
fn a_secret_field_disables_text_input() {
    let mut window = window();
    window.make_secret();
    let out = window.out().expect("the disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
    // An input method that sends anyway reaches nothing.
    window.commit("x");
    window.preedit("y", -1, -1);
    window.done(2);
    assert_eq!(window.first(), (String::new(), false, (0, 0)));
}

#[test]
fn a_secret_field_sends_no_surrounding_text() {
    let mut window = window();
    window.make_secret();
    window.out();
    window.key(CODE_A);
    assert_eq!(window.first().0, "a", "typed through the keyboard");
    assert!(window.out().is_none(), "nothing of it is sent");
    window.send(TextInputSignal::Leave);
    window.send(TextInputSignal::Enter);
    let out = window.out().expect("an enter disables a secret");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
}

#[test]
fn a_secret_sends_no_cursor_rectangle() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    let plain = window.out().and_then(|out| out.rectangle);
    assert!(plain.is_some(), "a plain field's caret is sent");
    window.make_secret();
    let out = window.out().expect("the disable");
    assert!(out.rectangle.is_none(), "a secret's is not");
    // What the app answers for a secret keeps no width when converted.
    let app = window.fixture.driver.core.app();
    let rect = app.ime_rect(0, 3).expect("a secret's box");
    assert_eq!(
        cursor_rectangle(rect, 1.0).map(|r| (r[0], r[2])),
        Some((0, 0))
    );
}

#[test]
fn a_focus_that_leaves_the_fields_disables() {
    let mut window = window();
    window.focus(None);
    assert_eq!(window.out().and_then(|out| out.enable), Some(false));
    window.commit("x");
    window.done(2);
    assert_eq!(window.first().0, "");
}

#[test]
fn a_leave_removes_the_preedit() {
    let mut window = window();
    window.commit("ab");
    window.preedit("かな", -1, -1);
    window.done(1);
    assert_eq!(window.first(), ("abかな".into(), true, (4, 4)));
    window.send(TextInputSignal::Leave);
    assert_eq!(window.first(), ("ab".into(), false, (2, 2)));
}

#[test]
fn a_key_keeps_the_preedit_before_it_acts() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    // A dead key's accent shows as composing text: it does not take the preedit's place.
    window.key(CODE_ACUTE);
    assert_eq!(window.first(), ("かな\u{b4}".into(), true, (3, 3)));
    let out = window.out().expect("the input method starts again");
    assert_eq!(out.enable, Some(true));
    assert_eq!(surrounding_of(&out), Some(("かな", 6, 6)));
}

#[test]
fn a_letter_keeps_the_preedit_before_it_types() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    window.key(CODE_A);
    assert_eq!(window.first(), ("かなa".into(), false, (3, 3)));
    let out = window.out().expect("the input method starts again");
    assert_eq!(out.enable, Some(true));
    assert_eq!(surrounding_of(&out), Some(("かなa", 7, 7)));
}

#[test]
fn an_app_ended_preedit_restarts_the_input_method() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    window
        .fixture
        .driver
        .core
        .ime_edit(ImeEdit::FinishComposing);
    window.app(|| {});
    let out = window.out().expect("the input method starts again");
    assert_eq!(out.enable, Some(true));
    // The next `done` removes nothing: the preedit is the field's text now.
    window.commit("x");
    window.done(2);
    assert_eq!(window.first().0, "かなx");
}

#[test]
fn an_app_change_is_sent_as_other() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    window.out();
    let buffer = window.form.first.buffer;
    window.app(|| buffer.update(|b| b.set_selection_utf16(0, 0)));
    let out = window.out().expect("the new state");
    assert!(out.cause_other && out.enable.is_none());
    assert_eq!(surrounding_of(&out), Some(("abc", 0, 0)));
}

#[test]
fn a_request_at_rest_makes_no_heap_operation() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    window.out();
    let driver = &mut window.fixture.driver;
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        driver.input(false, T);
        assert!(driver.text_input_requests().is_none());
    });
    assert_eq!(ops, 0);
}

#[test]
fn committed_text_is_wiped_after_the_edit() {
    // What the app itself frees of a commit's text.
    let mut direct = window();
    let ((), app_frees) = watch(MARKER, || {
        direct.fixture.driver.core.ime_edit(ImeEdit::Commit {
            text: MARKER.to_owned(),
            cursor: 1,
        });
    });
    let mut window = window();
    let ((), frees) = watch(MARKER, || {
        window.commit(MARKER);
        window.done(1);
        drop(window.out());
    });
    assert_eq!(window.first().0, MARKER);
    assert_eq!(frees, app_frees, "the host adds no unwiped copy");
}

#[test]
fn preedit_text_is_wiped_after_the_edit() {
    let mut direct = window();
    let ((), app_frees) = watch(MARKER, || {
        direct.fixture.driver.core.ime_edit(ImeEdit::Compose {
            text: MARKER.to_owned(),
            cursor: 1,
        });
    });
    let mut window = window();
    let ((), frees) = watch(MARKER, || {
        window.preedit(MARKER, -1, -1);
        window.done(1);
        drop(window.out());
    });
    assert_eq!(window.first().0, MARKER);
    assert_eq!(frees, app_frees, "the host adds no unwiped copy");
}

#[test]
fn a_replaced_or_refused_text_is_wiped() {
    let mut window = window();
    let ((), frees) = watch(MARKER, || {
        window.commit(MARKER);
        window.preedit(MARKER, -1, -1);
        // Both replaced before their `done`.
        window.commit("x");
        window.preedit("y", -1, -1);
    });
    assert_eq!(frees, 0);
    let ((), frees) = watch(MARKER, || {
        window.commit(MARKER);
        // A bad cursor refuses the whole `done`.
        window.preedit(MARKER, 1, 99);
        window.done(1);
    });
    assert_eq!(frees, 0);
    let ((), frees) = watch(MARKER, || {
        window.preedit(MARKER, -1, -1);
        window.send(TextInputSignal::Leave);
    });
    assert_eq!(frees, 0, "a leave wipes what waits");
    assert_eq!(window.first().0, "");
}

#[test]
fn a_secret_buffer_disables_text_input() {
    let mut window = window();
    window.focus(Some(window.form.second));
    let out = window.out().expect("the disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
    window.commit("x");
    window.done(2);
    let buffer = window.form.second.buffer;
    let app = window.fixture.driver.core.app_mut();
    assert_eq!(app.update(|| buffer.with(|b| b.text().len())), 0);
}

#[test]
fn a_modifier_keeps_the_composition() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    window.key(CODE_SHIFT);
    window.key(CODE_CONTROL);
    assert_eq!(window.first(), ("かな".into(), true, (2, 2)));
    assert!(window.out().is_none(), "no new connection");
}

#[test]
fn a_restart_keeps_the_preedit_as_typed() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    // A config change restarts input on the same field: a new connection.
    let config = window.form.first.config;
    window.app(|| config.set(config.get_untracked().with_suggestions(false)));
    let out = window.out().expect("the enable");
    assert_eq!(out.enable, Some(true));
    assert_eq!(window.first(), ("かな".into(), false, (2, 2)));
    window.commit("x");
    window.done(3);
    assert_eq!(window.first(), ("かなx".into(), false, (3, 3)));
}

#[test]
fn the_caret_is_measured_after_its_frame() {
    let mut window = window();
    let empty = window.fixture.driver.core.app().ime_rect(0, 0);
    let empty = empty
        .and_then(|rect| cursor_rectangle(rect, 1.0))
        .expect("a caret");
    window.commit("hello");
    window.done(1);
    // Measured on the last paint, which has not laid out the commit.
    window.out();
    window.settle(NextWake::Vsync);
    let laid_out = window
        .out()
        .and_then(|out| out.rectangle)
        .expect("measured again");
    assert!(laid_out[0] > empty[0], "the caret moved right");
    window.settle(NextWake::Vsync);
    assert!(window.out().is_none(), "once");
}

#[test]
fn a_released_object_ends_the_preedit() {
    let mut window = window();
    window.preedit("かな", -1, -1);
    window.done(1);
    window.out();
    window.send(TextInputSignal::Released);
    assert_eq!(window.first(), (String::new(), false, (0, 0)));
    window.send(TextInputSignal::Enter);
    assert_eq!(window.out().and_then(|out| out.enable), Some(true));
    // The new object's first commit is serial 1.
    window.commit("x");
    window.done(1);
    let out = window.out().expect("the new state");
    assert_eq!(surrounding_of(&out), Some(("x", 1, 1)));
}

#[test]
fn a_secret_focused_while_away_is_disabled() {
    let mut window = window();
    window.send(TextInputSignal::Leave);
    window.focus(Some(window.form.second));
    assert!(
        window.out().is_none(),
        "nothing reaches a compositor that left"
    );
    window.send(TextInputSignal::Enter);
    let out = window.out().expect("the earlier enable ends");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
}

#[test]
fn a_refused_done_restarts_the_input_method() {
    let mut window = window();
    window.commit("a\u{1F600}");
    window.done(1);
    window.out();
    // Two bytes into U+1F600.
    window.send(TextInputSignal::Delete {
        before: 2,
        after: 0,
    });
    window.done(2);
    let out = window.out().expect("the input method starts again");
    assert_eq!(out.enable, Some(true));
    assert_eq!(surrounding_of(&out), Some(("a\u{1F600}", 5, 5)));
    // A refused event does the same.
    window.preedit("x", 5, 5);
    window.done(3);
    assert_eq!(window.out().and_then(|out| out.enable), Some(true));
    assert_eq!(window.first().0, "a\u{1F600}");
}

#[test]
fn a_field_with_no_copy_sends_no_surrounding_text() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    window.out();
    let config = window.form.first.config;
    window.app(|| config.set(config.get_untracked().with_copy_allowed(false)));
    let out = window.out().expect("the enable");
    assert!(out.surrounding.is_none(), "its text stays in it");
    assert!(out.rectangle.is_some(), "the caret is no text");
    let content = out.content.expect("a content type");
    assert_ne!(content.hint & hint::SENSITIVE_DATA, 0);
    window.commit("d");
    window.done(3);
    let out = window.out().expect("the new state");
    assert!(out.surrounding.is_none());
    assert_eq!(window.first().0, "abcd", "the input method still types");
}

#[test]
fn nothing_of_a_secret_is_read() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    window.out();
    // The old field's selection report is taken after the focus went to the secret.
    let (buffer, focus, second) = (
        window.form.first.buffer,
        window.form.focus,
        window.form.second,
    );
    window.app(|| {
        buffer.update(|b| b.set_selection_utf16(0, 0));
        focus.set(Some(second.id));
    });
    let out = window.out().expect("the disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.surrounding.is_none() && out.rectangle.is_none());
    let view = field_view(&window.fixture.driver.core);
    assert!(view.surrounding.is_none() && view.rectangle.is_none());
    assert!(caret_rectangle(&window.fixture.driver.core).is_none());
}

#[test]
fn the_caret_stays_put_at_fractional_scales() {
    let mut window = window();
    window.commit("abc");
    window.done(1);
    let at_one = caret_rectangle(&window.fixture.driver.core).expect("a caret at scale 1");
    let box_at_one = window
        .fixture
        .driver
        .core
        .app()
        .ime_rect(3, 3)
        .expect("its box");
    // The shell's own scale step: the default size in dp, at the compositor's 120ths.
    let mut window_scale = crate::wayland::scale::WindowScale::new(true);
    let outputs = crate::wayland::outputs::Outputs::default();
    for (step, scale_120ths) in [150_u32, 180].into_iter().enumerate() {
        assert!(window_scale.fractional_scale(scale_120ths));
        let asked = framebind_host::driver::Configure::default();
        let configure = window_scale.configure(asked, &outputs).configure;
        let scale = configure.scale;
        let at = T + FRAME_NS * (10 + 10 * i64::try_from(step).expect("small"));
        let next = window.fixture.configure(configure, at);
        window.fixture.settle(next, at + FRAME_NS);
        let core = &window.fixture.driver.core;
        assert_eq!(core.density(), scale, "the app lays out at {scale}");
        let scaled_box = core.app().ime_rect(3, 3).expect("its box");
        assert!(
            scaled_box[3] > box_at_one[3],
            "the box in px grows with the scale"
        );
        let rect = caret_rectangle(core).expect("a caret");
        for (side, (now, then)) in rect.iter().zip(at_one).enumerate() {
            assert!(
                (now - then).abs() <= 1,
                "side {side} at {scale}: {now} in surface units, {then} at scale 1"
            );
        }
    }
}

#[test]
fn a_text_dropped_at_a_move_is_wiped() {
    let mut window = window();
    let hop = window.form.hop;
    window.app(|| hop.set(Some(|first| !first.text().is_empty())));
    let ((), frees) = watch(MARKER, || {
        window.commit("k");
        window.preedit(MARKER, -1, -1);
        window.done(1);
        drop(window.out());
    });
    assert_eq!(window.first().0, "k");
    assert_eq!(frees, 0, "the preedit that was not for the secret");
}

#[test]
fn a_text_kept_out_by_a_panic_is_wiped() {
    let mut window = window();
    window.commit("ab");
    window.done(1);
    let hop = window.form.hop;
    window.app(|| {
        hop.set(Some(|first| {
            assert!(first.selection_utf16().0 != 0, "in the app");
            false
        }));
    });
    let edit = ImeEdit::Commit {
        text: MARKER.to_owned(),
        cursor: 1,
    };
    let core = &mut window.fixture.driver.core;
    let (ran, frees) = watch(MARKER, || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.ime_replace(Some((0, 1)), edit, None)
        }))
    });
    assert!(ran.is_err(), "the app's panic is told on");
    assert_eq!(frees, 0);
}

/// As below, with a key that kept the preedit before the focus moved, as Tab does.
#[test]
fn a_late_done_does_not_repeat_what_a_key_kept() {
    let mut window = window();
    window.preedit("ka", -1, -1);
    window.done(1);
    window.out();
    window.key(CODE_A);
    assert_eq!(window.first().0, "kaa");
    let first = window.form.first;
    window.focus(None);
    window.focus(Some(first));
    window.commit("ka");
    window.done(1);
    assert_eq!(window.first().0, "kaa", "not twice");
}

#[test]
fn a_late_done_does_not_repeat_what_the_field_before_kept() {
    let mut window = window();
    window.preedit("ka", -1, -1);
    window.done(1);
    let first = window.form.first;
    window.focus(None);
    window.focus(Some(first));
    assert_eq!(window.out().expect("the enable").enable, Some(true));
    assert_eq!(window.first().0, "ka", "kept as typed");
    // From before the compositor heard of the move: the end of that preedit, then a typed text.
    window.commit("ka");
    window.done(1);
    assert_eq!(window.first().0, "ka", "not twice");
    window.commit("2");
    window.done(1);
    assert_eq!(window.first().0, "ka2", "typed ahead, not lost");
}
