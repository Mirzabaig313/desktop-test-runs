//! Focus, the keyboard's calls, hardware keys and the platform outbox.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Edges, LayoutStyle, Offsets, Position};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use crate::test_support::Bomb;
use crate::{
    App, BuildCx, Capitalize, Dimension, EditColors, Editable, ElementId, EnterAction, ImeEdit,
    ImeSelection, ImeText, InputConfig, InputKind, Key, KeyEvent, MenuAction, Modifiers,
    PlatformRequest, PointerEvent, PointerPhase, Scope, Signal, TextInputConfig, Transform, Visual,
    clipboard_copy, clipboard_cut, clipboard_paste, create_scope, effect, signal,
};

const FONT: &[u8] =
    include_bytes!("../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const INK: Rgba = Rgba(20, 20, 20, 255);
const SCALE: f32 = 2.0;
/// Every field is 300 × 100 dp at x = 20 dp, with 4 dp of padding.
const LEFT: f32 = 20.0;
const PAD: f32 = 4.0;
/// Field a's and field b's top (dp).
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
    }
}

fn sel(start: usize, end: usize, composing: Option<(usize, usize)>) -> ImeSelection {
    ImeSelection {
        start,
        end,
        composing,
    }
}

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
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
    /// Owns `buffer` alone: disposing it kills the buffer and leaves the field's element.
    buffer_scope: Scope,
}

struct Fields {
    app: App,
    a: Field,
    b: Field,
    /// A button between the fields (an `on_tap`, no text input), for focus that points at an
    /// element that is not a field.
    plain: ElementId,
    /// Disposing it removes `plain`.
    plain_scope: Scope,
    focus: Signal<Option<ElementId>>,
    foreground: Signal<bool>,
    /// How many times the root was asked to reveal a caret.
    reveals: Rc<Cell<u32>>,
    /// What the fields' `on_action` and `on_menu` got.
    log: Log,
}

/// A field: an editable text element at (`LEFT`, `top`) whose tap focuses it. Its menu
/// handler logs the action, copies the selection (sensitive for a secret) on Copy and asks
/// for a paste on Paste.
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
            TextInputConfig {
                editable,
                buffer,
                input_config: Box::new(move || config(kind.get())),
                on_action: Some(Box::new(move |a| {
                    l1.borrow_mut().push(format!("{n1} {a:?}"))
                })),
                on_menu: Some(Box::new(move |m| {
                    l2.borrow_mut().push(format!("{n2} {m:?}"));
                    match m {
                        MenuAction::Copy => buffer.with(|b| {
                            clipboard_copy(b.selected_text(), b.is_secret());
                        }),
                        MenuAction::Paste => clipboard_paste(),
                        _ => {}
                    }
                })),
            },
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

/// Field a holds `a`, field b holds "b"; a button sits between them, and the root counts the
/// reveals it is asked for. Painted once, nothing focused, the outbox empty.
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
    /// Taps the middle of `f`'s first line (physical px).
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

// ---- focus -------------------------------------------------------------------------------

#[test]
fn tap_focus_starts_input_with_config() {
    let mut f = fields(EditBuffer::new("héllo"), InputKind::Email);
    assert_eq!(f.app.input_config(), None);
    assert_eq!(f.app.ime_selection(), None);
    f.tap(TOP_A);
    let focus = f.focus;
    assert_eq!(f.app.update(|| focus.get_untracked()), Some(f.a.id));
    // The caret is at the end of the 5 UTF-16 units.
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
    // Tapping it again starts nothing new.
    f.tap(TOP_A);
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn focus_change_and_clear_hide_keyboard() {
    let mut f = fields(EditBuffer::new("a"), InputKind::Text);
    f.focus_a();
    // Moving to another field restarts input there, with no hide in between.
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
    // Giving the focus up hides the keyboard.
    let focus = f.focus;
    f.app.update(|| focus.set(None));
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
    assert_eq!(f.app.input_config(), None);
    // Focus on an element without a text input stays; the keyboard, already hidden, is not
    // told again (`focus_on_a_button_stays_and_hides_keyboard` covers a field before it).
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
    // The field's composition ends, keeping its text, as when the focus is given up.
    assert_eq!(f.app.update(move || a.with(EditBuffer::composing)), None);
    assert_eq!(f.text(f.a), "hel");
    // The button is no keyboard target: every keyboard call is refused.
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
    // Later flushes and frames neither drop the focus nor hide again.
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
    // The keyboard was already hidden.
    assert_eq!(f.app.take_requests(), []);
    // A focus set on an element that is already gone goes back at once too.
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
    // Nothing in the fixture redraws on a focus change, so each step flips the theme to get a
    // painted frame (the reveal check runs after a paint).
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
    // How many times a binding on the signal ran: an equal `set` would still wake it.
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
    // The same value writes nothing, so nothing runs and no frame is wanted.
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
    // Painting the field over its dead buffer paints nothing new and does not panic, before
    // and after a relayout (which lays its kept content out again).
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
    // Each time the focus goes back to `None` this moves it on: twice to the removed button
    // (each dropped by a flush round), then to field b in the last round, which has no input
    // sync left. So the focus is b, but the keyboard was never started for it.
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
    // Nothing flushes in between: keyboard calls are refused until b's input is started.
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
    // The next flush starts it, and then they reach b.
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
    // Removed in a frame (a timer, say) works the same way.
    f.tap(TOP_B);
    f.app.take_requests();
    let b = f.b.scope;
    f.app.update(|| {
        crate::after(0.0, move || b.dispose());
    });
    f.app.frame(SECOND_NS);
    assert_eq!(f.app.take_requests(), [PlatformRequest::HideKeyboard]);
}

/// A root that shows field a (holding "abc") and a button while `shown` is true and nothing
/// while it is false: hiding them detaches both, alive. While `bounce` is true, an effect puts
/// them back as soon as they are hidden, in the same flush. `runs` logs what each children run
/// was given.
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

/// A holder with field a (holding "abc") and a 100 dp button in it, faded to opacity 0 while
/// `faded` and moved by `shift` dp (a transform on the holder): attached either way.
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

/// Re-review (Minor 5): only detaching drops the focus; an attached element that is hidden
/// or moved off screen keeps it.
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
    // Attached again, it does not take the focus back by itself.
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
    // Nothing focused yet: every call is refused.
    assert!(!f.app.ime_edit(ImeEdit::Commit {
        text: "x".into(),
        cursor: 1,
    }));
    f.focus_a();
    let scope = f.a.scope;
    let buffer = f.a.buffer;
    // Keep the buffer alive past the field, as a screen's state would.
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

// ---- reports to the keyboard ---------------------------------------------------------------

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
    // A caret placed inside a grapheme is rounded, and the keyboard is told where it went,
    // even though the selection did not move.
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
    // A selection-only change by the app is a selection report.
    f.edit(f.a, |b| b.select(0, 2));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 2, None))]
    );
    // A text change by the app restarts input.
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
    // So does a config change (the eye button revealing the secret).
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
    // An unrelated update reports nothing.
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
    // The app moving the selection inside the batch waits too.
    f.edit(f.a, |b| b.select(0, 1));
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [], "still inside the outer batch");
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 1, None))]
    );
    assert_eq!(f.text(f.a), "ab");
    // An unbalanced end changes nothing and reports nothing.
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.text(f.a), "ab");
    // The next edit reports at once: the count did not go below zero.
    assert!(f.app.ime_edit(ImeEdit::FinishComposing));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(0, 1, None))]
    );

    // A batch left open is closed when the focus moves.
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
    // Focus moves to b: a keeps its text, without the underline.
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
    // Focus given up: the same.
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
    // A new connection: the keyboard believes nothing is composing, and Rust agrees. It reads
    // the state itself, so nothing is reported.
    assert!(f.app.ime_edit(ImeEdit::Reset));
    assert_eq!(f.app.take_requests(), []);
    assert_eq!(f.app.ime_selection(), Some((sel(3, 3, None), 3)));
    // The next commit goes at the caret, not over "hel".
    assert!(f.app.ime_edit(ImeEdit::Commit {
        text: "p".into(),
        cursor: 1,
    }));
    assert_eq!(f.text(f.a), "help");
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(4, 4, None))]
    );

    // A batch the old connection left open does not hold back the new one's reports.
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
    // A copy that failed is never confirmed; another copy's confirmation does nothing.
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

    // A selection that changed before the confirmation is left alone.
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

// ---- secrets --------------------------------------------------------------------------------

#[test]
fn cut_refuses_a_secret_buffer() {
    // Fields never offer Cut on a secret, but app code can call `clipboard_cut` itself: it must
    // queue no copy (a plaintext, non-sensitive one) and delete nothing.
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
    // A secret field over a buffer that is not `new_secret`: what the keyboard reads is still
    // bullets, in release builds too.
    let mut f = fields(
        EditBuffer::new("pass"),
        InputKind::Secret { revealed: false },
    );
    f.focus_a();
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("••••".into()));
    f.edit(f.a, |b| b.select(1, 3));
    assert_eq!(f.app.ime_text(ImeText::Selected), Some("••".into()));
    assert_eq!(f.app.ime_text(ImeText::After(10)), Some("•".into()));
    // Revealed, it is still a secret to the keyboard.
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•".into()));
}

#[test]
fn a_revealed_secret_field_over_a_plain_buffer_is_a_secret_to_the_text_too() {
    // I2: the keyboard and accessibility key a secret on the field or the buffer, and so does
    // the text: a revealed secret field over a plain buffer is never kept in the paragraph
    // cache, and every copy of it the editor drops is wiped.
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
    // A copy for the widget (its `on_change`) is wiped after the call.
    let w = crate::element::wipes();
    let editable = f.a.editable;
    let seen = f.app.update(move || editable.with_text(str::to_owned));
    assert_eq!(seen.as_deref(), Some("hunter2"));
    assert_eq!(crate::element::wipes(), w + 1, "the copy is wiped");
    // Masked again, the plaintext the element held is wiped.
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: false }));
    assert_eq!(f.app.text_content(f.a.id).as_deref(), Some("•••••••"));
    assert_eq!(crate::element::wipes(), w + 2, "the plaintext is wiped");

    // A plain field over a plain buffer is neither: its text is kept, and nothing is wiped.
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
    // One bullet per UTF-16 unit, so offsets line up: 👍 is two.
    assert_eq!(f.app.ime_selection(), Some((sel(5, 5, None), 5)));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•••••".into()));
    assert_eq!(f.app.ime_text(ImeText::After(10)), Some(String::new()));
    assert_eq!(f.app.ime_text(ImeText::Selected), None, "nothing selected");
    // "a👍s": four units.
    f.edit(f.a, |b| b.select(1, 7));
    assert_eq!(f.app.ime_text(ImeText::Selected), Some("••••".into()));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some("•".into()));
    f.edit(f.a, |b| b.set_caret(0));
    assert_eq!(f.app.ime_text(ImeText::Before(10)), Some(String::new()));
    assert_eq!(f.app.ime_text(ImeText::After(4)), Some("••••".into()));

    // Neither keyboard edits nor requests ever print the text.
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

// ---- keys -----------------------------------------------------------------------------------

#[test]
fn keys_move_and_extend() {
    let mut f = fields(EditBuffer::new("one two"), InputKind::Text);
    f.focus_a();
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert_eq!(f.selection(f.a), (6, 6));
    assert!(f.app.key_event(KeyEvent::new(Key::Left, SHIFT)));
    assert_eq!(f.selection(f.a), (6, 5));
    // Reported as a selection change, never a restart.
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
    // Typing and deleting are keyboard edits too: no restart.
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
    // Escape, control characters and Meta shortcuts are not the field's.
    assert!(!f.app.key_event(KeyEvent::new(Key::Escape, NONE)));
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('\u{7}'), NONE)));
    assert!(!f.app.key_event(KeyEvent::new(
        Key::Char('q'),
        Modifiers { meta: true, ..NONE }
    )));
    assert_eq!(f.text(f.a), "oe two");
    // Tab is no edit either: it moves the focus on, to the button.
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
    // Through the short line and back to the same column.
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
    // A horizontal move drops the goal: down from column 1 through the short line stays at 1.
    f.edit(f.a, |b| b.set_caret(2));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (11, 11));
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (13, 13), "column 1 of the last line");
    // Shift extends; past the last line is the end of the text.
    assert!(f.app.key_event(KeyEvent::new(Key::Down, SHIFT)));
    assert_eq!(f.selection(f.a), (13, 20));
    // Up with a selection and no Shift collapses to its start.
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
    // The keyboard's own editor action goes the same way.
    assert!(f.app.ime_edit(ImeEdit::Action(EnterAction::Next)));
    assert_eq!(f.log(), ["a Next"]);

    let kind = f.a.kind;
    f.app.update(|| kind.set(InputKind::Multiline));
    assert!(f.app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(f.text(f.a), "ab\n");
    assert_eq!(f.log(), Vec::<String>::new());
}

/// Each repeat of a held Enter could be one more sign-in: it is taken and calls nothing. A
/// multiline field's newline goes on repeating.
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
    // framebind-core leaves the doing to the widget: nothing was selected, cut or typed.
    assert_eq!(f.text(f.a), "abc");
    assert_eq!(f.selection(f.a), (3, 3));
    assert_eq!(f.app.take_requests(), [PlatformRequest::Paste]);
    // Other Ctrl letters are not the field's.
    assert!(!f.app.key_event(KeyEvent::new(Key::Char('z'), CTRL)));
    assert_eq!(f.text(f.a), "abc");
}

// ---- clipboard ------------------------------------------------------------------------------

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
    // The timer counts from the next frame (a key carries no time).
    f.app.frame(t0);
    f.app.frame(t0 + 59_999_000_000);
    assert_eq!(f.app.take_requests(), []);
    // A plain copy meanwhile gets a later serial and no clear of its own.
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

    // The clear comes even when the field that copied is gone by then.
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
    // Ctrl+V asks the platform, which answers with `paste`.
    assert!(f.app.key_event(KeyEvent::new(Key::Char('v'), CTRL)));
    assert_eq!(f.app.take_requests(), [PlatformRequest::Paste]);
    // "el" (2 bytes) out, room for 5 of the 6 in.
    assert!(f.app.paste("XYZWQR"));
    assert_eq!(f.text(f.a), "hXYZWQlo");
    assert_eq!(f.selection(f.a), (6, 6));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(6, 6, None))]
    );
    // A full buffer takes nothing more.
    assert!(f.app.paste("!"));
    assert_eq!(f.text(f.a), "hXYZWQlo");
}

// ---- 2d-3 ---------------------------------------------------------------------------------

#[test]
fn goal_x_goes_with_any_other_key_or_selection_change() {
    // Lines: "abcdefgh" (0..8), "ab" (9..11), "abcdefgh" (12..20).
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
    // Left then Right puts the caret back where Down left it; the goal is gone all the same.
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14), "column 2, where the caret is");
    // A key that moves nothing (End at the line's end) drops it too.
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::End, NONE)));
    assert_eq!(f.selection(f.a), (11, 11));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    // So does a selection change from elsewhere, even one that comes back.
    column_six(&mut f);
    f.edit(f.a, |b| b.set_caret(10));
    f.edit(f.a, |b| b.set_caret(11));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    // And one from the keyboard.
    column_six(&mut f);
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 10, end: 10 }));
    assert!(f.app.ime_edit(ImeEdit::SetSelection { start: 11, end: 11 }));
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (14, 14));
    // Down after Down keeps it.
    column_six(&mut f);
    assert!(f.app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(f.selection(f.a), (18, 18));
}

/// Gives field `f` a new text input over `buffer` whose `on_menu` counts its calls, selects
/// everything and then panics, and whose config holds `token`.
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
            TextInputConfig {
                editable: f.editable,
                buffer,
                input_config: Box::new(move || {
                    let _held = &token;
                    config(kind)
                }),
                on_action: None,
                on_menu: Some(Box::new(move |_| {
                    calls.set(calls.get() + 1);
                    buffer.update(|b| b.select(0, 3));
                    panic!("menu");
                })),
            },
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
            TextInputConfig {
                editable: field.editable,
                buffer,
                input_config: Box::new(|| config(InputKind::Text)),
                on_action: None,
                on_menu: Some(Box::new(move |_| {
                    written.set(written.get_untracked() + 1);
                    std::panic::panic_any(Bomb::new())
                })),
            },
        );
    });
    let menu_calls: [fn(&mut App) -> bool; 2] = [
        |app| app.key_event(KeyEvent::new(Key::Char('a'), CTRL)),
        |app| app.ime_edit(ImeEdit::Menu(MenuAction::Copy)),
    ];
    for call in menu_calls {
        let app = &mut f.app;
        // The effect's panic in the flush unwinds while the handler's payload is held: dropped
        // then, that payload would abort the process.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(app)));
        let payload = ran.expect_err("a panic is re-raised");
        assert!(payload.is::<Bomb>(), "the handler's, the first");
        // Its drop panics by design.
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
    // Replaced again: the old config (and what it holds) is dropped.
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
    // A new connection reads the same config: the next edit is no restart.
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
    // Every kind is a masked secret over this buffer; only a revealed secret shows.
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
    // Rewritten to the same length with the caret where it was: only the revision tells.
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
    // M1: not only on the lock path.
    let mut f = fields(EditBuffer::new("a private note"), InputKind::Text);
    f.app.accessibility_tree();
    assert!(!f.app.a11y_cache_is_empty());
    let w = crate::element::wipes();
    f.edit(f.a, |b| b.insert("!"));
    f.app.frame(SECOND_NS).expect("the edit shows");
    f.app.accessibility_tree();
    assert_eq!(crate::element::wipes(), w + 1, "the old value is wiped");
    // The field goes: its value is forgotten at the next build, wiped.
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
    // The next build reads the fields again.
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
    assert_eq!((press.key, press.mods), (Key::Tab, NONE));
    assert!(
        !press.repeat && !press.soft,
        "a hardware press, not a repeat"
    );
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(KeyEvent::new(Key::Char('a'), ctrl).mods, ctrl);
    let held = KeyEvent::new(Key::Enter, NONE).with_repeat(true);
    assert!(held.repeat && !held.soft);
    let typed = held.with_soft(true).with_repeat(false);
    assert!(typed.soft && !typed.repeat);
    assert_eq!((typed.key, typed.mods), (Key::Enter, NONE));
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
