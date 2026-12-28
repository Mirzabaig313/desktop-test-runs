//! Focus, the keyboard's calls, hardware keys and the platform outbox.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Edges, LayoutStyle, Offsets, Position};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use crate::test_support::{Bomb, NO_KEYS as NONE};
use crate::{
    App, BuildCx, Capitalize, Dimension, EditColors, Editable, ElementId, EnterAction, ImeEdit,
    ImeSelection, ImeText, InputConfig, InputKind, Key, KeyEvent, MenuAction, Modifiers,
    PlatformRequest, PointerEvent, PointerPhase, Scope, Signal, TextInputConfig, Transform, Visual,
    clipboard_copy, clipboard_cut, clipboard_paste, create_scope, effect, signal,
};

const FONT: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const INK: Rgba = Rgba(20, 20, 20, 255);
const SCALE: f32 = 2.0;
/// Every field is 300 × 100 dp at x = 20 dp, with 4 dp of padding.
const LEFT: f32 = 20.0;
const PAD: f32 = 4.0;
const TOP_A: f32 = 30.0;
const TOP_B: f32 = 200.0;

const SECOND_NS: i64 = 1_000_000_000;

type Log = Rc<RefCell<Vec<String>>>;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn style() -> (TextStyle, Rgba) {
    (TextStyle::new(16.0).with_line_height(1.25), INK)
}

fn config(kind: InputKind) -> InputConfig {
    InputConfig {
        kind,
        action: EnterAction::Done,
        suggestions: !matches!(kind, InputKind::Secret { .. }),
        capitalize: Capitalize::Sentences,
        read_only: false,
        copy_allowed: true,
        autofill: None,
    }
}

fn sel(start: usize, end: usize, composing: Option<(usize, usize)>) -> ImeSelection {
    ImeSelection {
        start,
        end,
        composing,
    }
}

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

#[derive(Clone, Copy)]
struct Field {
    id: ElementId,
    editable: Editable,
    buffer: Signal<EditBuffer>,
    kind: Signal<InputKind>,
    /// Disposing it removes the field.
    scope: Scope,
    /// Owns `buffer` alone. Disposing it leaves the element.
    buffer_scope: Scope,
}

struct Fields {
    app: App,
    a: Field,
    b: Field,
    /// A button between the fields.
    plain: ElementId,
    /// Disposing it removes `plain`.
    plain_scope: Scope,
    focus: Signal<Option<ElementId>>,
    foreground: Signal<bool>,
    /// How often the root was asked to reveal a caret.
    reveals: Rc<Cell<u32>>,
    /// What the fields' `on_action` and `on_menu` got.
    log: Log,
}

/// An editable text element at (`LEFT`, `top`) that a tap focuses. Its menu handler logs the action
/// and carries out Copy and Paste.
fn field(
    cx: &mut BuildCx,
    buffer: EditBuffer,
    kind: InputKind,
    top: f32,
    name: &str,
    log: &Log,
) -> Field {
    let buffer_scope = create_scope(None);
    let buffer = buffer_scope.run(|| signal(buffer));
    let kind = signal(kind);
    let scope = create_scope(None);
    let focus = cx.env().focus;
    let (id, editable) = scope.run(|| {
        let text = cx.text(String::new, style);
        cx.bind_layout(text, move || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                start: Some(LEFT),
                top: Some(top),
                ..Offsets::default()
            },
            width: Dimension::Dp(300.0),
            height: Dimension::Dp(100.0),
            padding: Edges::all(PAD),
            ..LayoutStyle::default()
        });
        let editable = cx.editable(
            text,
            buffer,
            move || matches!(kind.get(), InputKind::Secret { revealed: false }),
            || true,
            || EditColors {
                caret: INK,
                selection: INK,
                composing: INK,
            },
        );
        cx.on_tap(text, move || focus.set(Some(text)));
        let (l1, l2) = (log.clone(), log.clone());
        let (n1, n2) = (name.to_owned(), name.to_owned());
        cx.text_input(
            text,
            TextInputConfig::new(editable, buffer, move || config(kind.get()))
                .with_on_action(move |a| l1.borrow_mut().push(format!("{n1} {a:?}")))
                .with_on_menu(move |m| {
                    l2.borrow_mut().push(format!("{n2} {m:?}"));
                    match m {
                        MenuAction::Copy => buffer.with(|b| {
                            clipboard_copy(b.selected_text(), b.is_secret());
                        }),
                        MenuAction::Paste => clipboard_paste(),
                        _ => {}
                    }
                }),
        );
        (text, editable)
    });
    Field {
        id,
        editable,
        buffer,
        kind,
        scope,
        buffer_scope,
    }
}

/// Field a holds `a` and field b holds "b". Painted once, nothing focused, the outbox empty.
fn fields(a: EditBuffer, kind: InputKind) -> Fields {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let log: Log = Rc::default();
    let l = log.clone();
    let reveals = Rc::new(Cell::new(0));
    let r = reveals.clone();
    let app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.on_reveal(root, move |_, _| r.set(r.get() + 1));
            let fa = field(cx, a, kind, TOP_A, "a", &l);
            let fb = field(cx, EditBuffer::new("b"), InputKind::Text, TOP_B, "b", &l);
            let plain_scope = create_scope(None);
            let plain = plain_scope.run(|| {
                let plain = cx.element();
                cx.on_tap(plain, || {});
                plain
            });
            let env = cx.env();
            o.set(Some((
                fa,
                fb,
                plain,
                plain_scope,
                env.focus,
                env.foreground,
            )));
            cx.set_children(root, &[fa.id, plain, fb.id]);
            root
        }
    });
    let (a, b, plain, plain_scope, focus, foreground) = out.get().expect("built");
    let mut app = app;
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    assert_eq!(app.take_requests(), []);
    Fields {
        app,
        a,
        b,
        plain,
        plain_scope,
        focus,
        foreground,
        reveals,
        log,
    }
}

impl Fields {
    /// Taps the middle of the first line of the field at `top`.
    fn tap(&mut self, top: f32) {
        let (x, y) = ((LEFT + 150.0) * SCALE, (top + 10.0) * SCALE);
        self.app
            .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
        self.app
            .pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
    }

    fn focus_a(&mut self) {
        self.tap(TOP_A);
        assert!(matches!(
            self.app.take_requests()[..],
            [PlatformRequest::StartInput { .. }]
        ));
    }

    fn text(&mut self, f: Field) -> String {
        self.app.update(|| f.buffer.with(|b| b.text().to_owned()))
    }

    fn selection(&mut self, f: Field) -> (usize, usize) {
        self.app
            .update(|| f.buffer.with(|b| (b.anchor(), b.focus())))
    }

    fn edit(&mut self, f: Field, change: impl FnOnce(&mut EditBuffer) + 'static) {
        let buffer = f.buffer;
        self.app.update(move || buffer.update(change));
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

#[test]
fn tap_focus_starts_input_with_config() {
    let mut f = fields(EditBuffer::new("héllo"), InputKind::Email);
    assert_eq!(f.app.input_config(), None);
    assert_eq!(f.app.ime_selection(), None);
    f.tap(TOP_A);
    let focus = f.focus;
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(f.a.id));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Email),
            selection: sel(5, 5, None),
            len_utf16: 5,
            focus_moved: true,
        }]
    );
    assert_eq!(f.app.input_config(), Some(config(InputKind::Email)));
    assert_eq!(f.app.ime_selection(), Some((sel(5, 5, None), 5)));
    f.tap(TOP_A);
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn focus_change_and_clear_hide_keyboard() {
    let mut f = fields(EditBuffer::new("a"), InputKind::Text);
    f.focus_a();
    f.tap(TOP_B);
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Text),
            selection: sel(1, 1, None),
            len_utf16: 1,
            focus_moved: true,
        }]
    );
    let focus = f.focus;
    f.app.update(|| focus.set(None));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(f.app.input_config(), None);
    let plain = f.plain;
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(plain));
}

#[test]
fn focus_on_a_button_stays_and_hides_keyboard() {
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    let a = f.a.buffer;
    f.focus_a();
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "hel".into(),
        cursor: 1,
    }));
    f.app.take_requests();
    let (focus, plain) = (f.focus, f.plain);
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(plain));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(f.app.update(move || a.with(EditBuffer::composing)), None);
    assert_eq!(f.text(f.a), "hel");
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!f.app.paste("x"));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), None);
    assert_eq!(f.app.ime_selection(), None);
    assert_eq!(f.app.input_config(), None);
    assert_eq!(f.text(f.a), "hel");
    f.app.frame(SECOND_NS);
    f.app.update(|| ());
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(plain));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn focus_on_removed_element_goes_back_to_none() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let (focus, plain, scope) = (f.focus, f.plain, f.plain_scope);
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    f.app.update(|| scope.dispose());
    assert_eq!(f.app.update(|| focus.get_untracked()), None);
    assert_eq!(f.app.take_requests(), []);
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(f.app.update(|| focus.get_untracked()), None);
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn focus_from_button_back_to_field_restarts_input() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let (focus, plain) = (f.focus, f.plain);
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    f.tap(TOP_A);
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(f.a.id));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Text),
            selection: sel(3, 3, None),
            len_utf16: 3,
            focus_moved: true,
        }]
    );
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert_eq!(f.text(f.a), "abcx");
}

#[test]
fn focus_from_button_back_to_field_reveals_again() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    // The reveal check runs after a paint. A focus change does not repaint this fixture, but a
    // theme switch does.
    let paint = |f: &mut Fields, n: i64| {
        f.app.set_system_dark(n % 2 == 1);
        f.app.frame(n * SECOND_NS).expect("a painted frame");
    };
    f.focus_a();
    paint(&mut f, 1);
    assert_eq!(f.reveals.get(), 1, "focusing the field reveals its caret");
    paint(&mut f, 2);
    assert_eq!(f.reveals.get(), 1, "nothing changed");
    let (focus, plain, a) = (f.focus, f.plain, f.a.id);
    f.app.update(|| focus.set(Some(plain)));
    paint(&mut f, 3);
    assert_eq!(
        f.reveals.get(),
        2,
        "a button has no caret: its box is revealed"
    );
    paint(&mut f, 4);
    assert_eq!(f.reveals.get(), 2, "once");
    f.app.update(|| focus.set(Some(a)));
    paint(&mut f, 5);
    assert_eq!(
        f.reveals.get(),
        3,
        "the focus coming back to the field reveals it again"
    );
}

#[test]
fn set_foreground_updates_env() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    f.app.frame(SECOND_NS);
    let (focus, foreground) = (f.focus, f.foreground);
    // Even an equal `set` would run the binding.
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    f.app.update(move || {
        effect(move || {
            foreground.get();
            r.set(r.get() + 1);
        })
    });
    assert_eq!(runs.get(), 1);
    assert!(f.app.update(|| foreground.get_untracked()), "true at start");
    f.app.set_foreground(true);
    assert_eq!(runs.get(), 1);
    assert!(f.app.frame(2 * SECOND_NS).is_none());
    f.app.set_foreground(false);
    assert_eq!(runs.get(), 2);
    assert!(!f.app.update(|| foreground.get_untracked()));
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(f.a.id));
    assert_eq!(f.app.take_requests(), []);
    f.app.set_foreground(false);
    assert_eq!(runs.get(), 2);
    f.app.set_foreground(true);
    assert_eq!(runs.get(), 3);
    assert!(f.app.update(|| foreground.get_untracked()));
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(f.a.id));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn focused_field_with_dead_buffer_keeps_focus_and_hides_keyboard() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let (focus, a, buffer_scope) = (f.focus, f.a.id, f.a.buffer_scope);
    f.app.update(|| buffer_scope.dispose());
    // The relayout lays out the kept content again.
    f.app.frame(SECOND_NS);
    f.app.set_font_scale(2.0);
    assert!(f.app.frame(2 * SECOND_NS).is_some());
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(a));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(f.app.input_target(), None);
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!f.app.paste("x"));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), None);
    assert_eq!(f.app.ime_selection(), None);
    assert_eq!(f.app.input_config(), None);
    f.app.update(|| ());
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(a));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn keyboard_calls_wait_for_field_start() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let (focus, plain, plain_scope, b) = (f.focus, f.plain, f.plain_scope, f.b);
    f.app.update(|| plain_scope.dispose());
    // Moves the focus on each time it goes back to `None`: twice to the removed button, then to
    // field b in the last round of the flush. The keyboard is then not started for b yet.
    let moves = Rc::new(Cell::new(0));
    let m = moves.clone();
    f.app.update(move || {
        effect(move || {
            if focus.get().is_none() && m.get() < 3 {
                m.set(m.get() + 1);
                focus.set(Some(if m.get() < 3 { plain } else { b.id }));
            }
        })
    });
    f.app.update(|| focus.set(Some(plain)));
    assert_eq!(moves.get(), 3);
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!f.app.paste("x"));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), None);
    assert_eq!(f.app.ime_selection(), None);
    assert_eq!(f.app.input_config(), None);
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(b.id));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Text),
            selection: sel(1, 1, None),
            len_utf16: 1,
            focus_moved: true,
        }]
    );
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert_eq!(f.text(b), "bx");
}

#[test]
fn focused_field_removed_hides_keyboard() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let scope = f.a.scope;
    f.app.update(|| scope.dispose());
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    let focus = f.focus;
    assert_eq!(f.app.update(|| focus.get_untracked()), None);
    f.tap(TOP_B);
    f.app.take_requests();
    let b = f.b.scope;
    f.app.update(|| {
        crate::after(0, move || b.dispose());
    });
    f.app.frame(SECOND_NS);
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
}

/// The root shows field a and a button while `shown` is true. Hiding detaches both, still alive.
/// While `bounce` is true, an effect puts them back in the same flush. `runs` logs the children.
struct Detachable {
    app: App,
    field: Field,
    button: ElementId,
    shown: Signal<bool>,
    bounce: Signal<bool>,
    focus: Signal<Option<ElementId>>,
    runs: Rc<RefCell<Vec<bool>>>,
}

fn detachable() -> Detachable {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let runs: Rc<RefCell<Vec<bool>>> = Rc::default();
    let r = runs.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let log: Log = Rc::default();
            let fa = field(
                cx,
                EditBuffer::new("abc"),
                InputKind::Text,
                TOP_A,
                "a",
                &log,
            );
            let button = cx.element();
            cx.on_tap(button, || {});
            let (shown, bounce) = (signal(true), signal(false));
            let (a, r) = (fa.id, r.clone());
            cx.bind_children(root, move |_| {
                let on = shown.get();
                r.borrow_mut().push(on);
                if on { vec![a, button] } else { vec![] }
            });
            effect(move || {
                if !shown.get() && bounce.get_untracked() {
                    shown.set(true);
                }
            });
            o.set(Some((fa, button, shown, bounce, cx.env().focus)));
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (field, button, shown, bounce, focus) = out.get().expect("built");
    runs.borrow_mut().clear();
    Detachable {
        app,
        field,
        button,
        shown,
        bounce,
        focus,
        runs,
    }
}

/// Field a and a button in a holder that `faded` fades out and `shift` moves. Both stay attached.
struct Hideable {
    app: App,
    field: Field,
    button: ElementId,
    faded: Signal<bool>,
    shift: Signal<f32>,
    focus: Signal<Option<ElementId>>,
}

fn hideable() -> Hideable {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let log: Log = Rc::default();
            let fa = field(
                cx,
                EditBuffer::new("abc"),
                InputKind::Text,
                TOP_A,
                "a",
                &log,
            );
            let button = cx.element();
            cx.on_tap(button, || {});
            cx.bind_layout(button, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            let (faded, shift) = (signal(false), signal(0.0_f32));
            let holder = cx.element();
            cx.set_children(holder, &[fa.id, button]);
            cx.bind_visual(holder, move || {
                Visual::default().opacity(if faded.get() { 0.0 } else { 1.0 })
            });
            cx.bind_transform(holder, move || Transform::translate(shift.get(), 0.0));
            cx.set_children(root, &[holder]);
            o.set(Some((fa, button, faded, shift, cx.env().focus)));
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (field, button, faded, shift, focus) = out.get().expect("built");
    Hideable {
        app,
        field,
        button,
        faded,
        shift,
        focus,
    }
}

#[test]
fn a_focused_button_hidden_or_moved_off_screen_keeps_the_focus() {
    let mut h = hideable();
    let (focus, button, faded, shift) = (h.focus, h.button, h.faded, h.shift);
    h.app.update(|| focus.set(Some(button)));
    h.app.update(|| faded.set(true));
    h.app.frame(SECOND_NS);
    assert_eq!(
        h.app.update(|| focus.get_untracked()),
        Some(button),
        "faded out"
    );
    h.app.update(|| {
        faded.set(false);
        shift.set(10_000.0);
    });
    h.app.frame(2 * SECOND_NS);
    assert_eq!(
        h.app.update(|| focus.get_untracked()),
        Some(button),
        "off screen"
    );
}

#[test]
fn a_focused_field_hidden_or_moved_off_screen_keeps_the_focus_and_the_keyboard() {
    let mut h = hideable();
    let (focus, id, faded, shift, buffer) = (h.focus, h.field.id, h.faded, h.shift, h.field.buffer);
    h.app.update(|| focus.set(Some(id)));
    assert!(matches!(
        h.app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    h.app.update(|| faded.set(true));
    h.app.frame(SECOND_NS);
    h.app.update(|| shift.set(10_000.0));
    h.app.frame(2 * SECOND_NS);
    assert_eq!(h.app.update(|| focus.get_untracked()), Some(id));
    assert!(
        !h.app
            .take_requests()
            .contains(&PlatformRequest::HideKeyboard),
        "the keyboard stays"
    );
    assert!(h.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    let text = h.app.update(|| buffer.with(|b| b.text().to_owned()));
    assert_eq!(text, "abcx", "typing still reaches it");
}

#[test]
fn a_focused_button_that_is_detached_loses_the_focus() {
    let mut d = detachable();
    let (focus, button, shown) = (d.focus, d.button, d.shown);
    d.app.update(|| focus.set(Some(button)));
    assert_eq!(d.app.update(|| focus.get_untracked()), Some(button));
    d.app.update(|| shown.set(false));
    assert_eq!(d.app.update(|| focus.get_untracked()), None);
    assert_eq!(d.app.take_requests(), [], "no keyboard was up");
    d.app.update(|| shown.set(true));
    assert_eq!(d.app.update(|| focus.get_untracked()), None);
}

#[test]
fn a_focused_field_that_is_detached_hides_the_keyboard_and_takes_no_typing() {
    let mut d = detachable();
    let (focus, id, shown, buffer) = (d.focus, d.field.id, d.shown, d.field.buffer);
    d.app.update(|| focus.set(Some(id)));
    assert!(matches!(
        d.app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    assert!(d.app.ime_edit(ImeEdit::Compose {
        text: "de".into(),
        cursor: 1,
    }));
    d.app.take_requests();
    d.app.update(|| shown.set(false));
    assert_eq!(d.app.update(|| focus.get_untracked()), None);
    assert_eq!(d.app.take_requests(), [PlatformRequest::HideKeyboard]);
    let composing = d.app.update(|| buffer.with(|b| b.composing()));
    assert_eq!(composing, None, "the field it left stopped composing");
    assert!(!d.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!d.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    let text = d.app.update(|| buffer.with(|b| b.text().to_owned()));
    assert_eq!(
        text, "abcde",
        "the composed text stays; no typing reached it"
    );
}

#[test]
fn an_element_detached_and_attached_again_in_one_flush_keeps_the_focus() {
    let mut d = detachable();
    let (focus, button, shown, bounce) = (d.focus, d.button, d.shown, d.bounce);
    d.app.update(|| focus.set(Some(button)));
    d.app.update(|| bounce.set(true));
    d.app.update(|| shown.set(false));
    assert_eq!(
        *d.runs.borrow(),
        [false, true],
        "detached, then attached again, in one flush"
    );
    assert_eq!(d.app.update(|| focus.get_untracked()), Some(button));
}

#[test]
fn ime_calls_after_removal_are_ignored() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    f.focus_a();
    let scope = f.a.scope;
    let buffer = f.a.buffer;
    // Keeps the buffer alive past the field, as a screen's state would.
    let kept = f.app.update(|| buffer.get_untracked());
    f.app.update(|| scope.dispose());
    f.app.take_requests();
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert!(!f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!f.app.paste("x"));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), None);
    assert_eq!(f.app.ime_selection(), None);
    assert_eq!(f.app.input_config(), None);
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(kept.text(), "abc");
}

#[test]
fn ime_commit_reports_selection_not_restart() {
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    f.focus_a();
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "he".into(),
        cursor: 1,
    }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, Some((0, 2))))]
    );
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "hello".into(),
        cursor: 1,
    }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(5, 5, None))]
    );
    assert_eq!(f.text(f.a), "hello");
    // A caret inside a grapheme is rounded, and the keyboard has to be told, although the selection
    // did not move.
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "e\u{301}".into(),
        cursor: 1,
    }));
    f.app.take_requests();
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 5, end: 5 }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(5, 5, None))]
    );
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 6, end: 6 }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(5, 5, None))]
    );
    assert_eq!(f.app.ime_text(ImeText::After(2)), Some("e\u{301}".into()));
}

#[test]
fn programmatic_text_change_restarts_input() {
    let mut f = fields(
        EditBuffer::new("abc"),
        InputKind::Secret { revealed: false },
    );
    f.focus_a();
    f.edit(f.a, |b| b.select(0, 2));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 2, None))]
    );
    f.edit(f.a, |b| b.set_text("wxyz"));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Secret { revealed: false }),
            selection: sel(4, 4, None),
            len_utf16: 4,
            focus_moved: false,
        }]
    );
    // The eye button that reveals the secret changes the config.
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Secret { revealed: true }),
            selection: sel(4, 4, None),
            len_utf16: 4,
            focus_moved: false,
        }]
    );
    f.app.update(|| {});
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn batch_defers_one_selection_report() {
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    f.focus_a();
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "a".into(),
        cursor: 1,
    }));
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "b".into(),
        cursor: 1,
    }));
    f.edit(f.a, |b| b.select(0, 1));
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [], "still inside the outer batch");
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 1, None))]
    );
    assert_eq!(f.text(f.a), "ab");
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.text(f.a), "ab");
    assert!(f.app.ime_edit(ImeEdit::FinishComposing));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 1, None))]
    );

    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    f.tap(TOP_B);
    f.app.take_requests();
    f.tap(TOP_A);
    f.app.take_requests();
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 2, end: 2 }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, None))]
    );
}

#[test]
fn focus_leaving_a_field_finishes_its_composition() {
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    let composing = |f: &mut Fields, buffer: Signal<EditBuffer>| {
        f.app.update(move || buffer.with(EditBuffer::composing))
    };
    let (a, b) = (f.a.buffer, f.b.buffer);
    f.focus_a();
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "hel".into(),
        cursor: 1,
    }));
    f.app.take_requests();
    f.tap(TOP_B);
    assert_eq!(composing(&mut f, a), None);
    assert_eq!(f.text(f.a), "hel");
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Text),
            selection: sel(1, 1, None),
            len_utf16: 1,
            focus_moved: true,
        }]
    );
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "x".into(),
        cursor: 1,
    }));
    let focus = f.focus;
    f.app.update(|| focus.set(None));
    assert_eq!(composing(&mut f, b), None);
    assert_eq!(f.text(f.b), "bx");
}

#[test]
fn reset_finishes_composing_and_closes_batches() {
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    f.focus_a();
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "hel".into(),
        cursor: 1,
    }));
    f.app.take_requests();
    // The keyboard reads the state itself, so nothing is reported.
    assert!(f.app.ime_edit(ImeEdit::Reset));
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.app.ime_selection(), Some((sel(3, 3, None), 3)));
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "p".into(),
        cursor: 1,
    }));
    assert_eq!(f.text(f.a), "help");
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(4, 4, None))]
    );

    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(f.app.ime_edit(ImeEdit::Reset));
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "!".into(),
        cursor: 1,
    }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(5, 5, None))]
    );
}

#[test]
fn cut_deletes_only_once_the_copy_is_confirmed() {
    let mut f = fields(EditBuffer::new("hello world"), InputKind::Text);
    f.focus_a();
    let buffer = f.a.buffer;
    f.edit(f.a, |b| b.select(6, 11));
    f.app.take_requests();
    f.app.update(move || clipboard_cut(buffer));
    let requests = f.app.take_requests();
    let [
        PlatformRequest::Copy {
            text,
            sensitive: false,
            serial,
        },
    ] = &requests[..]
    else {
        panic!("one plain copy: {requests:?}");
    };
    assert_eq!(text, "world");
    let serial = *serial;
    assert_eq!(f.text(f.a), "hello world", "not before the clip is set");
    assert!(!f.app.confirm_copy(serial + 1));
    assert_eq!(f.text(f.a), "hello world");
    assert!(f.app.confirm_copy(serial));
    assert_eq!(f.text(f.a), "hello ");
    assert_eq!(f.selection(f.a), (6, 6));
    assert!(matches!(
        f.app.take_requests()[..],
        [PlatformRequest::StartInput { .. }]
    ));
    assert!(!f.app.confirm_copy(serial), "once");

    f.edit(f.a, |b| b.select(0, 5));
    f.app.update(move || clipboard_cut(buffer));
    let serial = match f.app.take_requests()[..] {
        [_, PlatformRequest::Copy { serial, .. }] | [PlatformRequest::Copy { serial, .. }] => {
            serial
        }
        ref r => panic!("{r:?}"),
    };
    f.edit(f.a, |b| b.select(0, 2));
    assert!(!f.app.confirm_copy(serial));
    assert_eq!(f.text(f.a), "hello ");
}

#[test]
fn clipboard_cut_on_dead_buffer_does_nothing() {
    let mut f = fields(EditBuffer::new("hello world"), InputKind::Text);
    f.edit(f.a, |b| b.select(0, 5));
    f.app.take_requests();
    let (buffer, buffer_scope) = (f.a.buffer, f.a.buffer_scope);
    f.app.update(|| buffer_scope.dispose());
    f.app.update(move || clipboard_cut(buffer));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn cut_refuses_a_secret_buffer() {
    // A field never offers Cut on a secret, but app code can call `clipboard_cut`.
    let mut buffer = EditBuffer::new_secret();
    buffer.insert("hunter2");
    let mut f = fields(buffer, InputKind::Secret { revealed: true });
    f.focus_a();
    let buffer = f.a.buffer;
    f.edit(f.a, |b| b.select(0, 7));
    f.app.take_requests();
    f.app.update(move || clipboard_cut(buffer));
    let requests = f.app.take_requests();
    assert!(
        !requests
            .iter()
            .any(|r| matches!(r, PlatformRequest::Copy { .. })),
        "{requests:?}"
    );
    assert!(!f.app.confirm_copy(0) && !f.app.confirm_copy(1));
    assert_eq!(f.text(f.a), "hunter2");
}

#[test]
fn secret_config_masks_a_plain_buffer() {
    // The secret kind over a plain buffer.
    let mut f = fields(
        EditBuffer::new("pass"),
        InputKind::Secret { revealed: false },
    );
    f.focus_a();
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("••••".into()));
    f.edit(f.a, |b| b.select(1, 3));
    assert_eq!(f.app.ime_text(ImeText::Selected), Some("••".into()));
    assert_eq!(f.app.ime_text(ImeText::After(10)), Some("•".into()));
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•".into()));
}

#[test]
fn a_revealed_secret_field_over_a_plain_buffer_is_a_secret_to_the_text_too() {
    // The secret kind over a plain buffer. Its text must not stay in the paragraph cache, and every
    // copy of it has to be wiped.
    let mut f = fields(EditBuffer::new(""), InputKind::Secret { revealed: false });
    f.focus_a();
    let cached = f.app.text_painter_mut().cached_paragraphs();
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    f.app.ime_edit(ImeEdit::Commit {
        text: "hunter2".into(),
        cursor: 1,
    });
    f.app.frame(SECOND_NS).expect("the revealed text shows");
    assert_eq!(f.app.text_content(f.a.id).as_deref(), Some("hunter2"));
    assert_eq!(
        f.app.text_painter_mut().cached_paragraphs(),
        cached,
        "the revealed password is not kept"
    );
    // The copy for the widget's `on_change`.
    let w = crate::element::wipes();
    let editable = f.a.editable;
    let seen = f.app.update(move || editable.with_text(str::to_owned));
    assert_eq!(seen.as_deref(), Some("hunter2"));
    assert_eq!(crate::element::wipes(), w + 1, "the copy is wiped");
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: false }));
    assert_eq!(f.app.text_content(f.a.id).as_deref(), Some("•••••••"));
    assert_eq!(crate::element::wipes(), w + 2, "the plaintext is wiped");

    let mut g = fields(EditBuffer::new(""), InputKind::Text);
    g.focus_a();
    let cached = g.app.text_painter_mut().cached_paragraphs();
    g.app.ime_edit(ImeEdit::Commit {
        text: "a note".into(),
        cursor: 1,
    });
    g.app.frame(SECOND_NS).expect("the text shows");
    assert!(g.app.text_painter_mut().cached_paragraphs() > cached);
    let w = crate::element::wipes();
    let editable = g.a.editable;
    g.app.update(move || editable.with_text(str::to_owned));
    assert_eq!(crate::element::wipes(), w);
}

#[test]
fn secret_ime_text_is_bullets() {
    let mut buffer = EditBuffer::new_secret();
    buffer.insert("pa👍s");
    let mut f = fields(buffer, InputKind::Secret { revealed: false });
    f.focus_a();
    // One bullet per UTF-16 unit, and 👍 is two.
    assert_eq!(f.app.ime_selection(), Some((sel(5, 5, None), 5)));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•••••".into()));
    assert_eq!(f.app.ime_text(ImeText::After(10)), Some(String::new()));
    assert_eq!(f.app.ime_text(ImeText::Selected), None, "nothing selected");
    // "a👍s" is four units.
    f.edit(f.a, |b| b.select(1, 7));
    assert_eq!(f.app.ime_text(ImeText::Selected), Some("••••".into()));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•".into()));
    f.edit(f.a, |b| b.set_caret(0));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some(String::new()));
    assert_eq!(f.app.ime_text(ImeText::After(4)), Some("••••".into()));

    let commit = ImeEdit::Commit {
        text: "hunter2".into(),
        cursor: 1,
    };
    assert!(!format!("{commit:?}").contains("hunter2"));
    let copy = PlatformRequest::Copy {
        text: "hunter2".into(),
        sensitive: true,
        serial: 1,
    };
    assert!(!format!("{copy:?}").contains("hunter2"));
    assert!(!format!("{:?}", Key::Char('q')).contains('q'));
}

#[test]
fn keys_move_and_extend() {
    let mut f = fields(EditBuffer::new("one two"), InputKind::Text);
    f.focus_a();
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert_eq!(f.selection(f.a), (6, 6));
    assert!(f.app.key_event(KeyEvent::new(Key::Left, SHIFT)));
    assert_eq!(f.selection(f.a), (6, 5));
    assert_eq!(
        f.app.take_requests(),
        [
            PlatformRequest::SelectionChanged(sel(6, 6, None)),
            PlatformRequest::SelectionChanged(sel(5, 6, None)),
        ]
    );
    assert!(f.app.key_event(KeyEvent::new(Key::Home, SHIFT)));
    assert_eq!(f.selection(f.a), (6, 0));
    assert!(f.app.key_event(KeyEvent::new(Key::End, NONE)));
    assert_eq!(f.selection(f.a), (7, 7));
    assert!(f.app.key_event(KeyEvent::new(Key::Left, CTRL)));
    assert_eq!(f.selection(f.a), (4, 4), "Ctrl+Left goes by word");
    assert!(f.app.key_event(KeyEvent::new(
        Key::Right,
        Modifiers {
            shift: true,
            ..CTRL
        }
    )));
    assert_eq!(f.selection(f.a), (4, 7));
    assert!(f.app.key_event(KeyEvent::new(Key::Home, CTRL)));
    assert_eq!(f.selection(f.a), (0, 0));
    assert!(f.app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert_eq!(f.selection(f.a), (1, 1));
    f.app.take_requests();
    assert!(f.app.key_event(KeyEvent::new(Key::Char('X'), SHIFT)));
    assert!(f.app.key_event(KeyEvent::new(Key::Delete, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Backspace, NONE)));
    assert_eq!(f.text(f.a), "oe two");
    assert_eq!(
        f.app.take_requests(),
        [
            PlatformRequest::SelectionChanged(sel(2, 2, None)),
            PlatformRequest::SelectionChanged(sel(2, 2, None)),
            PlatformRequest::SelectionChanged(sel(1, 1, None)),
        ]
    );
    assert!(!f.app.key_event(KeyEvent::new(Key::Escape, NONE)));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('\u{7}'), NONE)));
    assert!(!f.app.key_event(KeyEvent::new(
        Key::Char('q'),
        Modifiers { meta: true, ..NONE }
    )));
    assert_eq!(f.text(f.a), "oe two");
    let (focus, plain) = (f.focus, f.plain);
    assert!(f.app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(plain));
    assert_eq!(f.text(f.a), "oe two");
}

#[test]
fn up_down_keep_goal_x() {
    let mut f = fields(
        EditBuffer::new("abcdefgh\nab\nabcdefgh"),
        InputKind::Multiline,
    );
    f.focus_a();
    f.edit(f.a, |b| b.set_caret(6));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (11, 11), "the end of the short line");
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(
        f.selection(f.a),
        (18, 18),
        "the goal column, not the short line's end"
    );
    assert!(f.app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(f.selection(f.a), (6, 6));
    f.edit(f.a, |b| b.set_caret(2));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (11, 11));
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (13, 13), "column 1 of the last line");
    assert!(f.app.key_event(KeyEvent::new(Key::Down, SHIFT)));
    assert_eq!(f.selection(f.a), (13, 20));
    assert!(f.app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(f.selection(f.a), (13, 13));
}

#[test]
fn enter_is_action_in_single_line_newline_in_multiline() {
    let mut f = fields(EditBuffer::new("ab"), InputKind::Text);
    f.focus_a();
    assert!(f.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(f.text(f.a), "ab");
    assert_eq!(f.log(), ["a Done"]);
    assert!(f.app.ime_edit(ImeEdit::Action(EnterAction::Next)));
    assert_eq!(f.log(), ["a Next"]);

    let kind = f.a.kind;
    f.app.update(|| kind.set(InputKind::Multiline));
    assert!(f.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(f.text(f.a), "ab\n");
    assert_eq!(f.log(), Vec::<String>::new());
}

/// Each repeat of a held Enter could sign in once more.
#[test]
fn a_held_enter_runs_the_action_once() {
    let mut f = fields(EditBuffer::new("ab"), InputKind::Text);
    f.focus_a();
    let held = KeyEvent::new(Key::Enter, NONE).with_repeat(true);
    assert!(f.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    for _ in 0..3 {
        assert!(f.app.key_event(held), "taken, so the platform acts on none");
    }
    assert_eq!(f.log(), ["a Done"]);

    let kind = f.a.kind;
    f.app.update(|| kind.set(InputKind::Multiline));
    assert!(f.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    for _ in 0..3 {
        assert!(f.app.key_event(held));
    }
    assert_eq!(f.text(f.a), "ab\n\n\n\n");
}

#[test]
fn ctrl_shortcuts_go_to_on_menu() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    for c in ['a', 'X', 'v'] {
        assert!(f.app.key_event(KeyEvent::new(Key::Char(c), CTRL)));
    }
    assert!(f.app.ime_edit(ImeEdit::Menu(MenuAction::SelectAll)));
    assert_eq!(f.log(), ["a SelectAll", "a Cut", "a Paste", "a SelectAll"]);
    assert_eq!(f.text(f.a), "abc");
    assert_eq!(f.selection(f.a), (3, 3));
    assert_eq!(f.app.take_requests(), [PlatformRequest::Paste]);
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('z'), CTRL)));
    assert_eq!(f.text(f.a), "abc");
}

#[test]
fn sensitive_copy_queues_clear_after_60s() {
    let mut buffer = EditBuffer::new_secret();
    buffer.insert("hunter2");
    let mut f = fields(buffer, InputKind::Secret { revealed: true });
    f.focus_a();
    f.edit(f.a, |b| b.select_all());
    f.app.take_requests();
    let t0 = SECOND_NS;
    f.app.frame(t0);
    assert!(f.app.key_event(KeyEvent::new(Key::Char('c'), CTRL)));
    let serial = match &f.app.take_requests()[..] {
        [
            PlatformRequest::Copy {
                text,
                sensitive: true,
                serial,
            },
        ] => {
            assert_eq!(text, "hunter2");
            *serial
        }
        other => panic!("{other:?}"),
    };
    // A key carries no time, so the timer counts from the next frame.
    f.app.frame(t0);
    f.app.frame(t0 + 59_999_000_000);
    assert_eq!(f.app.take_requests(), []);
    f.tap(TOP_B);
    f.app.take_requests();
    f.edit(f.b, |b| b.select_all());
    assert!(f.app.key_event(KeyEvent::new(Key::Char('c'), CTRL)));
    f.app.take_requests();
    assert!(f.app.next_deadline_ns().is_some());
    f.app.frame(t0 + 60 * SECOND_NS);
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::ClearClipboard { serial }]
    );
    f.app.frame(t0 + 200 * SECOND_NS);
    assert_eq!(
        f.app.take_requests(),
        [],
        "one clear, for the sensitive copy"
    );

    f.tap(TOP_A);
    f.app.take_requests();
    assert!(f.app.key_event(KeyEvent::new(Key::Char('c'), CTRL)));
    let serial = match &f.app.take_requests()[..] {
        [PlatformRequest::Copy { serial, .. }] => *serial,
        other => panic!("{other:?}"),
    };
    let scope = f.a.scope;
    f.app.update(|| scope.dispose());
    f.app.frame(t0 + 300 * SECOND_NS);
    f.app.frame(t0 + 360 * SECOND_NS);
    assert_eq!(
        f.app.take_requests(),
        [
            PlatformRequest::HideKeyboard,
            PlatformRequest::ClearClipboard { serial },
        ]
    );
}

#[test]
fn paste_inserts_at_selection_respecting_max_len() {
    let mut f = fields(EditBuffer::new("hello").with_max_len(8), InputKind::Text);
    f.focus_a();
    f.edit(f.a, |b| b.select(1, 3));
    f.app.take_requests();
    assert!(f.app.key_event(KeyEvent::new(Key::Char('v'), CTRL)));
    assert_eq!(f.app.take_requests(), [PlatformRequest::Paste]);
    // 2 bytes out, and room for 5 of the 6 in.
    assert!(f.app.paste("XYZWQR"));
    assert_eq!(f.text(f.a), "hXYZWQlo");
    assert_eq!(f.selection(f.a), (6, 6));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(6, 6, None))]
    );
    assert!(f.app.paste("!"));
    assert_eq!(f.text(f.a), "hXYZWQlo");
}

#[test]
fn goal_x_goes_with_any_other_key_or_selection_change() {
    // The lines are 0..8, 9..11 and 12..20.
    let mut f = fields(
        EditBuffer::new("abcdefgh\nab\nabcdefgh"),
        InputKind::Multiline,
    );
    f.focus_a();
    let column_six = |f: &mut Fields| {
        f.edit(f.a, |b| b.set_caret(6));
        assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
        assert_eq!(f.selection(f.a), (11, 11), "the end of the short line");
    };
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14), "column 2, where the caret is");
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::End, NONE)));
    assert_eq!(f.selection(f.a), (11, 11));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    column_six(&mut f);
    f.edit(f.a, |b| b.set_caret(10));
    f.edit(f.a, |b| b.set_caret(11));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    column_six(&mut f);
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 10, end: 10 }));
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 11, end: 11 }));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (18, 18));
}

/// Gives field `f` a text input whose `on_menu` counts its calls, selects everything and panics,
/// and whose config holds `token`.
fn panicking_menu(
    app: &mut App,
    f: Field,
    buffer: Signal<EditBuffer>,
    kind: InputKind,
    token: Rc<()>,
    calls: Rc<Cell<u32>>,
) {
    app.with_cx(move |cx| {
        cx.text_input(
            f.id,
            TextInputConfig::new(f.editable, buffer, move || {
                let _held = &token;
                config(kind)
            })
            .with_on_menu(move |_| {
                calls.set(calls.get() + 1);
                buffer.update(|b| b.select(0, 3));
                panic!("menu");
            }),
        );
    });
}

#[test]
fn panicking_on_menu_is_kept_and_the_flush_runs() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let calls = Rc::new(Cell::new(0));
    panicking_menu(
        &mut f.app,
        f.a,
        f.a.buffer,
        InputKind::Text,
        Rc::new(()),
        calls.clone(),
    );
    assert_eq!(f.app.take_requests(), [], "the same buffer and config");
    let menu_calls: [fn(&mut App) -> bool; 2] = [
        |app| app.key_event(KeyEvent::new(Key::Char('a'), CTRL)),
        |app| app.ime_edit(ImeEdit::Menu(MenuAction::Copy)),
    ];
    for call in menu_calls {
        f.edit(f.a, |b| b.set_caret(1));
        f.app.take_requests();
        let app = &mut f.app;
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(app)));
        assert!(ran.is_err(), "the panic propagates");
        assert_eq!(
            f.app.take_requests(),
            [PlatformRequest::SelectionChanged(sel(0, 3, None))],
            "the flush ran and told the keyboard"
        );
    }
    assert_eq!(calls.get(), 2, "the handler was kept");
}

#[test]
fn menu_panic_wins_over_effect_flush_panic() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let written = f.app.update(|| {
        let written = signal(0_u32);
        effect(move || {
            if written.get() != 0 {
                panic!("the effect panics");
            }
        });
        written
    });
    let (field, buffer) = (f.a, f.a.buffer);
    f.app.with_cx(move |cx| {
        cx.text_input(
            field.id,
            TextInputConfig::new(field.editable, buffer, || config(InputKind::Text)).with_on_menu(
                move |_| {
                    written.set(written.get_untracked() + 1);
                    std::panic::panic_any(Bomb::new())
                },
            ),
        );
    });
    let menu_calls: [fn(&mut App) -> bool; 2] = [
        |app| app.key_event(KeyEvent::new(Key::Char('a'), CTRL)),
        |app| app.ime_edit(ImeEdit::Menu(MenuAction::Copy)),
    ];
    for call in menu_calls {
        let app = &mut f.app;
        // Dropping the handler's payload while the effect's panic unwinds would abort the process.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(app)));
        let payload = ran.expect_err("a panic is re-raised");
        assert!(payload.is::<Bomb>(), "the handler's, the first");
        // Its drop panics.
        std::mem::forget(payload);
    }
}

#[test]
fn replacing_a_focused_fields_input_restarts_it() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    let old = Rc::new(());
    let buffer = f.app.update(|| signal(EditBuffer::new("wxyz")));
    let calls = Rc::new(Cell::new(0));
    panicking_menu(
        &mut f.app,
        f.a,
        buffer,
        InputKind::Email,
        old.clone(),
        calls.clone(),
    );
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: config(InputKind::Email),
            selection: sel(4, 4, None),
            len_utf16: 4,
            focus_moved: false,
        }]
    );
    assert_eq!(f.app.input_config(), Some(config(InputKind::Email)));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("wxyz".into()));
    let new = Rc::new(());
    panicking_menu(
        &mut f.app,
        f.a,
        f.a.buffer,
        InputKind::Url,
        new.clone(),
        calls,
    );
    assert_eq!(Rc::strong_count(&old), 1, "the old config went");
    assert_eq!(Rc::strong_count(&new), 2);
    assert!(matches!(
        f.app.take_requests()[..],
        [PlatformRequest::StartInput {
            config: InputConfig {
                kind: InputKind::Url,
                ..
            },
            len_utf16: 3,
            ..
        }]
    ));
}

#[test]
fn secret_buffer_marks_keyboard_secret_despite_plain_config() {
    let mut buffer = EditBuffer::new_secret();
    buffer.insert("pass");
    let mut f = fields(buffer, InputKind::Text);
    f.tap(TOP_A);
    let masked = InputConfig {
        kind: InputKind::Secret { revealed: false },
        suggestions: false,
        ..config(InputKind::Text)
    };
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::StartInput {
            config: masked,
            selection: sel(4, 4, None),
            len_utf16: 4,
            focus_moved: true,
        }]
    );
    assert_eq!(f.app.input_config(), Some(masked));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("••••".into()));
    f.edit(f.a, |b| b.select(1, 3));
    assert_eq!(f.app.ime_text(ImeText::Selected), Some("••".into()));
    assert_eq!(f.app.ime_text(ImeText::After(10)), Some("•".into()));
    f.app.take_requests();
    assert!(f.app.ime_edit(ImeEdit::Reset));
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, None))]
    );
    let kind = f.a.kind;
    for k in [
        InputKind::Multiline,
        InputKind::Email,
        InputKind::Url,
        InputKind::Number,
    ] {
        f.app.update(|| kind.set(k));
        assert_eq!(
            f.app.input_config().map(|c| c.kind),
            Some(InputKind::Secret { revealed: false }),
            "{k:?}"
        );
    }
    assert_eq!(
        f.app.take_requests(),
        [],
        "the keyboard's config never changed"
    );
    let revealed = InputKind::Secret { revealed: true };
    f.app.update(|| kind.set(revealed));
    assert_eq!(f.app.input_config(), Some(config(revealed)));
    assert!(matches!(
        f.app.take_requests()[..],
        [PlatformRequest::StartInput { config: c, .. }] if c == config(revealed)
    ));
}

#[test]
fn ime_revision_changes_with_the_text_only() {
    let mut f = fields(EditBuffer::new("ab"), InputKind::Text);
    assert_eq!(f.app.ime_revision(), None, "nothing focused");
    f.focus_a();
    let buffer = f.a.buffer;
    let revision = f.app.ime_revision().expect("a focused field");
    assert_eq!(revision, f.app.update(|| buffer.with(EditBuffer::revision)));
    f.app.update(|| buffer.update(|b| b.set_caret(1)));
    assert_eq!(
        f.app.ime_revision(),
        Some(revision),
        "a caret move is no change"
    );
    // Same length and same caret, so only the revision tells.
    f.app.update(|| {
        buffer.update(|b| {
            b.set_text("cd");
            b.set_caret(1);
        });
    });
    assert_eq!(f.app.ime_selection(), Some((sel(1, 1, None), 2)));
    assert_ne!(f.app.ime_revision(), Some(revision));
}

#[test]
fn a_value_kept_for_accessibility_is_wiped_when_replaced_or_forgotten() {
    let mut f = fields(EditBuffer::new("a private note"), InputKind::Text);
    f.app.accessibility_tree();
    assert!(!f.app.a11y_cache_is_empty());
    let w = crate::element::wipes();
    f.edit(f.a, |b| b.insert("!"));
    f.app.frame(SECOND_NS).expect("the edit shows");
    f.app.accessibility_tree();
    assert_eq!(crate::element::wipes(), w + 1, "the old value is wiped");
    let scope = f.a.scope;
    f.app.update(|| scope.dispose());
    f.app.frame(2 * SECOND_NS).expect("the removal shows");
    f.app.accessibility_tree();
    assert_eq!(
        crate::element::wipes(),
        w + 2,
        "the forgotten value is wiped"
    );
}

#[test]
fn clear_text_caches_wipes_the_values_kept_for_accessibility() {
    let mut f = fields(EditBuffer::new("a private note"), InputKind::Text);
    f.app.accessibility_tree();
    assert!(
        !f.app.a11y_cache_is_empty(),
        "a plain field's value is kept between builds"
    );
    let wipes = crate::element::wipes();
    f.app.clear_text_caches();
    assert!(f.app.a11y_cache_is_empty());
    assert!(crate::element::wipes() > wipes, "wiped, not just dropped");
    f.app
        .frame(SECOND_NS)
        .expect("cleared layouts want a frame");
    f.app.accessibility_tree();
    assert!(!f.app.a11y_cache_is_empty());
}

#[test]
fn key_events_are_built_by_new_and_the_flag_builders() {
    // `new` is a `const fn`.
    const PRESS: KeyEvent = KeyEvent::new(Key::Tab, NONE);
    let press = PRESS;
    assert_eq!((press.key, press.modifiers), (Key::Tab, NONE));
    assert!(
        !press.repeat && !press.soft,
        "a hardware press, not a repeat"
    );
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(KeyEvent::new(Key::Char('a'), ctrl).modifiers, ctrl);
    let held = KeyEvent::new(Key::Enter, NONE).with_repeat(true);
    assert!(held.repeat && !held.soft);
    let typed = held.with_soft(true).with_repeat(false);
    assert!(typed.soft && !typed.repeat);
    assert_eq!((typed.key, typed.modifiers), (Key::Enter, NONE));
}

mod builders;
mod copy_allowed;
mod cut;
mod debug;
mod filter;
mod focus_moved;
mod geometry;
mod key_code;
mod key_rules;
mod range;
mod read_only;
mod secret_buffer;
mod secret_flip;
mod secret_mask;
