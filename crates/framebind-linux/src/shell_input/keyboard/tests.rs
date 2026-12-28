//! The keyboard through the driver to an app with fields.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, ElementId, EnterAction, InputConfig, InputKind,
    Key, KeyEvent, LayoutStyle, MenuAction, Modifiers, Rgba, Signal, TextInputConfig,
    clipboard_copy, clipboard_paste, signal,
};
use framebind_host::AppConfig;
use framebind_host::testing::heap;
use framebind_text::{EditBuffer, TextStyle};

use super::*;
use crate::shell_input::seat::SeatEvents;
use crate::test_support::{Fixture, fixture_of};
use crate::wayland::keyboard::ModifierMasks;
use crate::wayland::keyboard::fake::*;
use crate::wayland::pointer::PointerSignal;
use crate::wayland::seat::Devices;
use framebind_host::driver::testing::{FRAME_NS, suspended};

#[path = "sent_text.rs"]
mod sent_text;

const INK: Rgba = Rgba(20, 20, 20, 255);
const RELEASED: u32 = 0;
const PRESSED: u32 = 1;
const BTN_LEFT: u32 = 0x110;

/// After every settling frame.
const T: i64 = FRAME_NS * 300;

/// In dp. The first field is at the window's top.
const FIELD_DP: f32 = 40.0;

const SEAT: Devices = Devices {
    pointer: true,
    keyboard: true,
    touch: false,
};

#[derive(Clone, Copy)]
struct Field {
    id: ElementId,
    buffer: Signal<EditBuffer>,
    config: Signal<InputConfig>,
}

#[derive(Clone, Copy)]
struct Form {
    first: Field,
    second: Field,
    /// Below the fields. A click on it focuses the second field.
    button: ElementId,
    focus: Signal<Option<ElementId>>,
}

type Seen = Rc<RefCell<Vec<String>>>;

/// A window with two fields and a button. The first field and the window have the focus. The app
/// records the menu actions of its fields and its shortcut, Alt+A.
struct Window {
    fixture: Fixture,
    form: Form,
    seen: Seen,
    table: Rc<RefCell<FakeTable>>,
}

fn field(cx: &mut BuildCx, seen: &Seen) -> Field {
    let buffer = signal(EditBuffer::new(""));
    let config = signal(InputConfig::new(
        InputKind::Text,
        EnterAction::Done,
        false,
        Capitalize::None,
    ));
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(id, || LayoutStyle {
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(FIELD_DP),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        id,
        buffer,
        move || config.get().kind == InputKind::Secret { revealed: false },
        || true,
        || EditColors::new(INK, INK, INK),
    );
    let focus = cx.env().focus;
    cx.on_tap(id, move || focus.set(Some(id)));
    let seen = Rc::clone(seen);
    cx.text_input(
        id,
        TextInputConfig::new(editable, buffer, move || config.get()).with_on_menu(move |action| {
            seen.borrow_mut().push(format!("{action:?}"));
            match action {
                MenuAction::Copy => buffer.with(|b| clipboard_copy(b.selected_text(), true)),
                MenuAction::Paste => clipboard_paste(),
                _ => {}
            }
        }),
    );
    Field { id, buffer, config }
}

fn window() -> Window {
    let seen = Seen::default();
    let form: Rc<Cell<Option<Form>>> = Rc::default();
    let (log, kept) = (Rc::clone(&seen), Rc::clone(&form));
    let config = AppConfig::new(move || {
        let (log, kept) = (Rc::clone(&log), Rc::clone(&kept));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let (first, second) = (field(cx, &log), field(cx, &log));
            let button = cx.element();
            cx.bind_layout(button, || LayoutStyle {
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(FIELD_DP),
                ..LayoutStyle::default()
            });
            let focus = cx.env().focus;
            cx.on_tap(button, move || focus.set(Some(second.id)));
            cx.set_children(root, &[first.id, second.id, button]);
            let alt = Modifiers {
                alt: true,
                ..Modifiers::default()
            };
            let back = Rc::clone(&log);
            cx.on_back(root, signal(true), move |_| {
                back.borrow_mut().push("back".into());
                true
            });
            let log = Rc::clone(&log);
            cx.on_shortcut(root, Key::Char('a'), alt, move || {
                log.borrow_mut().push("shortcut".into());
            });
            kept.set(Some(Form {
                first,
                second,
                button,
                focus,
            }));
            root
        }
    });
    let mut fixture = fixture_of(config);
    let table: Rc<RefCell<FakeTable>> = Rc::default();
    let driver = &mut fixture.driver;
    driver.devices(SEAT, T);
    driver.compose_keys(Box::new(FakeCompose(Rc::clone(&table))));
    driver.key_layout(Box::new(FakeLayout::default()), T);
    let mut window = Window {
        fixture,
        form: form.get().expect("the root was built"),
        seen,
        table,
    };
    window.send(KeyboardSignal::RepeatInfo {
        rate: 40,
        delay_ms: 400,
    });
    window.send(KeyboardSignal::Enter);
    window.focus(window.form.first);
    window
}

impl Window {
    fn send(&mut self, signal: KeyboardSignal) -> NextWake {
        self.fixture.driver.keyboard(signal, T)
    }

    fn down(&mut self, code: u32) -> NextWake {
        self.send(KeyboardSignal::Key {
            code,
            state: PRESSED,
        })
    }

    fn up(&mut self, code: u32) {
        self.send(KeyboardSignal::Key {
            code,
            state: RELEASED,
        });
    }

    fn tap(&mut self, code: u32) {
        self.down(code);
        self.up(code);
    }

    fn hold(&mut self, depressed: u32) {
        self.send(KeyboardSignal::Modifiers(ModifierMasks {
            depressed,
            ..ModifierMasks::default()
        }));
    }

    /// Runs code of the app, then what the driver does after a call into it.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.fixture.driver.input(false, T);
    }

    fn focus(&mut self, field: Field) {
        let focus = self.form.focus;
        self.app(|| focus.set(Some(field.id)));
    }

    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.form.focus;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| focus.get_untracked())
    }

    /// The text of `field`, and whether some of it is composing.
    fn text(&mut self, field: Field) -> (String, bool) {
        let app = self.fixture.driver.core.app_mut();
        app.update(|| {
            field
                .buffer
                .with(|b| (b.text().to_owned(), b.composing().is_some()))
        })
    }

    fn first(&mut self) -> (String, bool) {
        self.text(self.form.first)
    }

    fn make_secret(&mut self, revealed: bool) {
        self.make_field_secret(self.form.first, revealed);
    }

    fn make_field_secret(&mut self, field: Field, revealed: bool) {
        let config = field.config;
        let kind = InputKind::Secret { revealed };
        self.app(|| config.set(config.get_untracked().with_kind(kind)));
    }

    /// Fires the held key's timer and returns its new setting.
    fn fire(&mut self) -> Option<TimerSetting> {
        let driver = &mut self.fixture.driver;
        driver.repeat_timer();
        driver.key_repeated(T);
        driver.repeat_timer()
    }

    fn pointer(&mut self, signals: &[PointerSignal]) {
        for signal in signals {
            self.fixture.driver.pointer(*signal, T);
        }
    }

    /// Presses the left button in the first field.
    fn press(&mut self) {
        self.pointer(&[
            PointerSignal::Enter {
                serial: 1,
                x: 20.0,
                y: 20.0,
            },
            PointerSignal::Frame,
            button(PRESSED),
            PointerSignal::Frame,
        ]);
    }

    /// What the app recorded since the last call.
    fn seen(&self) -> Vec<String> {
        self.seen.borrow_mut().drain(..).collect()
    }

    /// Whether a dead key waits, here or in the compose table.
    fn waits(&self) -> bool {
        let waits = self.fixture.driver.shell_input.keyboard.state.is_waiting();
        assert_eq!(waits, !self.table.borrow().sequence.is_empty());
        waits
    }
}

fn button(state: u32) -> PointerSignal {
    PointerSignal::Button {
        time_ms: 1,
        button: BTN_LEFT,
        state,
    }
}

fn text(expected: &str) -> (String, bool) {
    (expected.to_owned(), false)
}

fn composing(expected: &str) -> (String, bool) {
    (expected.to_owned(), true)
}

type WayOut = (&'static str, fn(&mut Window));

/// Each of these ends a held key and a dead key.
const WAYS_OUT: [WayOut; 6] = [
    ("leave", |window| {
        window.send(KeyboardSignal::Leave);
    }),
    ("suspend", |window| {
        window.fixture.configure(suspended(true), T);
    }),
    ("close", |window| window.fixture.driver.finish(0)),
    ("the keyboard goes", |window| {
        let offered = Devices {
            keyboard: false,
            ..SEAT
        };
        window.fixture.driver.devices(offered, T);
    }),
    ("the seat goes", |window| {
        window.fixture.driver.devices(Devices::default(), T);
    }),
    ("a new keymap", |window| {
        let layout = Box::new(FakeLayout::default());
        window.fixture.driver.key_layout(layout, T);
    }),
];

#[test]
fn typing_reaches_the_field() {
    let mut window = window();
    window.tap(CODE_A);
    window.hold(SHIFT);
    window.tap(CODE_X);
    window.hold(LEVEL3);
    window.tap(CODE_E);
    window.hold(0);
    assert_eq!(window.first(), text("aX€"));
    window.tap(CODE_BACKSPACE);
    assert_eq!(window.first(), text("aX"));
}

#[test]
fn tab_moves_the_focus() {
    let mut window = window();
    let (first, second) = (window.form.first, window.form.second);
    window.tap(CODE_TAB);
    assert_eq!(window.focused(), Some(second.id));
    window.tap(CODE_A);
    assert_eq!(window.text(second), text("a"));
    window.hold(SHIFT);
    window.tap(CODE_TAB);
    assert_eq!(window.focused(), Some(first.id));
}

#[test]
fn shortcuts_reach_the_field_and_the_app() {
    let mut window = window();
    for (mask, code, action) in [
        (CONTROL, CODE_C, "Copy"),
        (CONTROL, CODE_V, "Paste"),
        (CONTROL, CODE_X, "Cut"),
        (CONTROL, CODE_A, "SelectAll"),
        (SHIFT, CODE_INSERT, "Paste"),
        (CONTROL, CODE_INSERT, "Copy"),
        (SHIFT, CODE_DELETE, "Cut"),
        (ALT, CODE_A, "shortcut"),
    ] {
        window.hold(mask);
        window.tap(code);
        assert_eq!(window.seen(), [action], "{mask} {code}");
    }
    window.hold(ALT);
    window.tap(CODE_E);
    assert_eq!(window.first(), text(""), "Alt with a letter types nothing");
}

#[test]
fn a_taken_key_asks_for_a_frame() {
    let mut window = window();
    window.fixture.settle(NextWake::Vsync, T);
    assert_eq!(window.down(CODE_A), NextWake::Vsync);
    window.fixture.settle(NextWake::Vsync, T);
    assert_ne!(window.down(CODE_F5), NextWake::Vsync, "the app left it");
}

#[test]
fn a_held_key_types_on() {
    let mut window = window();
    window.down(CODE_A);
    let first = Some(TimerSetting::after_ns(400_000_000));
    assert_eq!(window.fixture.driver.repeat_timer(), first);
    window.fixture.driver.key_repeated(T);
    window.fixture.driver.key_repeated(T);
    assert_eq!(window.first(), text("aaa"));
    let next = Some(TimerSetting::after_ns(25_000_000));
    assert_eq!(window.fixture.driver.repeat_timer(), next);
}

#[test]
fn repeat_stops_at_rest() {
    let mut window = window();
    window.fixture.settle(NextWake::Vsync, T);
    assert!(window.fixture.driver.is_at_rest());
    window.down(CODE_F5);
    assert!(!window.fixture.driver.is_at_rest(), "its timer runs");
    window.fixture.driver.repeat_timer();
    window.up(CODE_F5);
    let timer = window.fixture.driver.repeat_timer();
    assert_eq!(timer, Some(TimerSetting::Cancel));
    assert!(window.fixture.driver.is_at_rest());
}

#[test]
fn every_way_out_ends_a_held_key() {
    for (name, way_out) in WAYS_OUT {
        let mut window = window();
        window.down(CODE_A);
        window.fixture.driver.repeat_timer();
        way_out(&mut window);
        let timer = window.fixture.driver.repeat_timer();
        assert_eq!(timer, Some(TimerSetting::Cancel), "{name}");
        let next = window.fixture.driver.key_repeated(T);
        assert_eq!(next, NextWake::Unchanged, "{name}");
        assert_eq!(window.first(), text("a"), "{name}");
    }
}

#[test]
fn every_way_out_ends_a_dead_key() {
    for (name, way_out) in WAYS_OUT {
        let mut window = window();
        window.tap(CODE_ACUTE);
        assert_eq!(window.first(), composing("´"));
        way_out(&mut window);
        assert!(!window.waits(), "{name}");
        assert_eq!(window.first(), text("´"), "{name}: it stays as typed");
    }
}

#[test]
fn focus_loss_cancels_and_releases_keys() {
    let mut window = window();
    window.focus(window.form.second);
    window.press();
    window.down(CODE_A);
    window.hold(CONTROL);
    window.fixture.driver.repeat_timer();
    window.send(KeyboardSignal::Leave);
    let timer = window.fixture.driver.repeat_timer();
    assert_eq!(timer, Some(TimerSetting::Cancel));
    window.pointer(&[button(RELEASED), PointerSignal::Frame]);
    let second = window.form.second;
    assert_eq!(window.focused(), Some(second.id), "the press taps nothing");
    window.tap(CODE_A);
    window.send(KeyboardSignal::Enter);
    window.tap(CODE_A);
    let expected = text("aa");
    assert_eq!(window.text(second), expected, "typing goes on where it was");
    assert_eq!(window.seen(), [""; 0], "Control is up");
}

#[test]
fn a_hidden_window_repeats_nothing() {
    let mut window = window();
    window.fixture.configure(suspended(true), T);
    window.down(CODE_A);
    assert_eq!(window.fixture.driver.repeat_timer(), None);
    assert_eq!(window.first(), text("a"), "it still has the keyboard");
}

#[test]
fn a_closed_window_takes_no_key() {
    let mut window = window();
    window.fixture.driver.finish(0);
    assert_eq!(window.down(CODE_A), NextWake::Unchanged);
    let layout = Box::new(FakeLayout::default());
    let next = window.fixture.driver.key_layout(layout, T);
    assert_eq!(next, NextWake::Unchanged);
    assert_eq!(window.first(), text(""));
}

#[test]
fn a_dead_key_shows_until_its_letter() {
    let mut window = window();
    window.tap(CODE_X);
    window.tap(CODE_ACUTE);
    assert_eq!(window.first(), composing("x´"));
    window.tap(CODE_E);
    assert_eq!(window.first(), text("xé"));
    window.tap(CODE_ACUTE);
    window.tap(CODE_BACKSPACE);
    assert_eq!(window.first(), text("xé"), "taken back");
    window.tap(CODE_ACUTE);
    window.tap(CODE_X);
    assert_eq!(window.first(), text("xé´x"));
}

/// A revealed password shows no accent either.
#[test]
fn a_secret_field_shows_no_dead_key() {
    for revealed in [false, true] {
        let mut window = window();
        window.make_secret(revealed);
        window.tap(CODE_X);
        window.tap(CODE_ACUTE);
        assert_eq!(window.first(), text("x"), "nothing of it is there");
        window.fixture.driver.input(true, T);
        window.fixture.settle(NextWake::Vsync, T);
        assert!(window.waits(), "a frame ends nothing");
        window.tap(CODE_E);
        assert_eq!(window.first(), text("xé"));
        // Removing the accent leaves the selection alone.
        let buffer = window.form.first.buffer;
        window.app(|| buffer.update(EditBuffer::select_all));
        window.tap(CODE_ACUTE);
        window.tap(CODE_BACKSPACE);
        assert_eq!(window.first(), text("xé"));
        // It never showed, so it is dropped.
        window.tap(CODE_ACUTE);
        window.send(KeyboardSignal::Leave);
        assert!(!window.waits());
        assert_eq!(window.first(), text("xé"));
    }
}

#[test]
fn the_compose_key_waits_through_a_frame() {
    let mut window = window();
    window.tap(CODE_MULTI);
    window.fixture.driver.input(true, T);
    window.fixture.settle(NextWake::Vsync, T);
    window.tap(CODE_A);
    window.tap(CODE_E);
    assert_eq!(window.first(), text("æ"));
}

#[test]
fn a_field_change_ends_a_dead_key() {
    let mut window = window();
    let second = window.form.second;
    window.tap(CODE_ACUTE);
    window.focus(second);
    assert!(!window.waits());
    assert_eq!(window.first(), text("´"));
    window.tap(CODE_E);
    assert_eq!(window.text(second), text("e"), "a letter of its own");
    // In a secret field, where nothing showed.
    window.make_secret(false);
    window.focus(window.form.first);
    window.tap(CODE_ACUTE);
    window.focus(second);
    assert!(!window.waits());
    assert_eq!(window.first(), text("´"));
}

#[test]
fn an_app_that_rewrites_the_field_ends_it() {
    let mut window = window();
    let buffer = window.form.first.buffer;
    window.tap(CODE_ACUTE);
    window.app(|| buffer.update(|b| b.set_text("´")));
    assert!(!window.waits());
    window.tap(CODE_E);
    assert_eq!(window.first(), text("´e"));
}

#[test]
fn a_read_only_field_takes_no_dead_key() {
    let mut window = window();
    let config = window.form.first.config;
    window.app(|| config.set(config.get_untracked().with_read_only(true)));
    window.tap(CODE_ACUTE);
    window.tap(CODE_E);
    assert!(!window.waits());
    assert_eq!(window.first(), text(""));
}

#[test]
fn a_press_takes_a_dead_key_out() {
    let mut window = window();
    window.tap(CODE_X);
    window.tap(CODE_ACUTE);
    window.press();
    assert!(!window.waits());
    assert_eq!(window.first(), text("x"));
}

#[test]
fn no_request_stays_behind() {
    let mut window = window();
    window.make_secret(true);
    for code in [CODE_A, CODE_X, CODE_E, CODE_TAB] {
        window.tap(code);
    }
    window.focus(window.form.first);
    window.hold(CONTROL);
    window.tap(CODE_A);
    window.tap(CODE_C);
    window.tap(CODE_V);
    assert!(window.fixture.driver.core.next_request().is_none());
}

#[test]
fn typing_writes_no_log_line() {
    let mut window = window();
    let before = window.fixture.lines();
    window.make_secret(false);
    for code in [CODE_A, CODE_ACUTE, CODE_E, CODE_F5, 9_999, u32::MAX] {
        window.tap(code);
    }
    window.down(CODE_A);
    window.fixture.driver.key_repeated(T);
    window.send(KeyboardSignal::Leave);
    assert_eq!(window.fixture.lines(), before);
}

#[test]
fn a_key_repeat_step_makes_no_heap_operation() {
    let mut window = window();
    let driver = &mut window.fixture.driver;
    let press = |code| KeyboardSignal::Key {
        code,
        state: PRESSED,
    };
    let _serial = heap::exclusive();
    // A key the app ignores, then one that moves the caret. The driver allocates nothing itself.
    for (code, key, expected) in [(CODE_F5, Key::F(5), 0), (CODE_RIGHT, Key::Right, 2)] {
        driver.keyboard(press(code), T);
        driver.key_repeated(T);
        let event = KeyEvent::new(key, Modifiers::default()).with_repeat(true);
        let own = heap::ops_here(|| {
            driver.core.key_event(event);
            while driver.core.next_request().is_some() {}
        });
        let mut timer = None;
        let ops = heap::ops_here(|| {
            driver.key_repeated(T);
            timer = driver.repeat_timer();
        });
        assert_eq!((ops, own), (expected, expected), "{key:?}");
        assert!(timer.is_some(), "it repeated");
    }
}

/// The app moves the focus from a password to a plain field while a letter is held.
#[test]
fn a_held_letter_stays_in_its_field() {
    let mut window = window();
    window.make_secret(false);
    let second = window.form.second;
    window.down(CODE_A);
    window.focus(second);
    assert_eq!(window.fire(), Some(TimerSetting::Cancel));
    window.fixture.driver.key_repeated(T);
    assert_eq!(window.text(second), text(""));
    assert_eq!(window.first(), text("a"));
}

/// The click of a held Space or Enter focuses a password field.
#[test]
fn a_held_press_on_a_button_types_nothing() {
    for code in [CODE_SPACE, CODE_ENTER] {
        let mut window = window();
        let (button, second, focus) = (window.form.button, window.form.second, window.form.focus);
        window.make_field_secret(second, false);
        window.app(|| focus.set(Some(button)));
        window.down(code);
        assert_eq!(
            window.focused(),
            Some(second.id),
            "{code}: the click focused it"
        );
        assert_eq!(window.fire(), Some(TimerSetting::Cancel), "{code}");
        assert_eq!(window.text(second), text(""), "{code}");
    }
}

#[test]
fn a_held_tab_goes_on_moving() {
    let mut window = window();
    let (second, button) = (window.form.second, window.form.button);
    window.down(CODE_TAB);
    assert_eq!(window.focused(), Some(second.id));
    let next = Some(TimerSetting::after_ns(25_000_000));
    assert_eq!(window.fire(), next);
    assert_eq!(window.focused(), Some(button));
}

#[test]
fn shift_and_keypad_0_do_not_paste() {
    let mut window = window();
    window.hold(NUM_LOCK | SHIFT);
    window.tap(CODE_KP_0);
    assert_eq!(window.seen(), [""; 0], "Insert alone");
    assert_eq!(window.first(), text(""));
    window.hold(SHIFT);
    window.tap(CODE_INSERT);
    assert_eq!(window.seen(), ["Paste"]);
}

#[test]
fn a_dead_key_then_enter_keeps_the_accent() {
    let mut window = window();
    window.tap(CODE_ACUTE);
    window.tap(CODE_ENTER);
    assert!(!window.waits());
    assert_eq!(window.first(), text("´"));
}

#[test]
fn a_dead_key_then_tab_stays_behind() {
    let mut window = window();
    let second = window.form.second;
    window.tap(CODE_ACUTE);
    window.tap(CODE_TAB);
    assert!(!window.waits());
    assert_eq!(window.focused(), Some(second.id));
    assert_eq!(window.first(), text("´"));
    assert_eq!(window.text(second), text(""));
}

#[test]
fn escape_goes_back_once_no_field_has_the_focus() {
    let mut window = window();
    window.tap(CODE_ESCAPE);
    assert_eq!(window.seen(), [""; 0], "it stays with the field");
    window.tap(CODE_ACUTE);
    window.tap(CODE_ESCAPE);
    assert_eq!(window.seen(), [""; 0], "it ends the dead key");
    let focus = window.form.focus;
    window.app(|| focus.set(None));
    window.fixture.settle(NextWake::Vsync, T);
    assert_eq!(window.down(CODE_ESCAPE), NextWake::Vsync);
    window.fixture.driver.key_repeated(T);
    window.up(CODE_ESCAPE);
    assert_eq!(window.seen(), ["back"]);
}
