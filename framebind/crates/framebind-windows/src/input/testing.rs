//! The window of the input's tests: an app with a target box and a text field over the driver
//! with the Windows input, and the messages a test sends it as Windows would.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Axis, AxisScroll, BackEvent, BuildCx, Capitalize, Cursor, Dimension, EditColors, ElementId,
    EnterAction, InputConfig, InputKind, Key, LayoutStyle, Modifiers, Offsets, Position, Rgba,
    Signal, TextInputConfig, Visual, signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::testing::{FRAME_NS, Fixture, fixture_with};
use framebind_host::vsync_arm::NextWake;
use framebind_text::{EditBuffer, TextStyle};

use super::keyboard::{KeyAnswer, KeyboardEvents};
use super::pointer::PointerEvents;
use super::{FIELD_KEYS, WindowsInput};
use crate::messages::ScreenPoint;
use crate::messages::key::key;
use crate::messages::pointer::{PointerInput, pointer};
use crate::messages::wheel::{WheelSettings, wheel};
use crate::test_support::fonts;

/// After every settling frame.
pub(super) const T: i64 = FRAME_NS * 300;

/// The target's side, at the window's top left; the field is below it.
const TARGET_DP: f32 = 100.0;
const FIELD_DP: f32 = 40.0;

/// On the target, and beside it and the field.
pub(super) const ON: (f32, f32) = (50.0, 50.0);
pub(super) const BESIDE: (f32, f32) = (500.0, 500.0);

/// The flags of a pointer message (the high word of its `wparam`).
pub(super) const IN_RANGE: u16 = 0x0002;
pub(super) const IN_CONTACT: u16 = 0x0004;
pub(super) const FIRST: u16 = 0x0010;
pub(super) const SECOND: u16 = 0x0020;
pub(super) const FOURTH: u16 = 0x0080;
pub(super) const PRIMARY: u16 = 0x2000;

/// `POINTER_INPUT_TYPE`.
pub(super) const PT_TOUCH: i32 = 2;
pub(super) const PT_MOUSE: i32 = 4;

pub(super) const ALT: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: true,
    meta: false,
};

type Seen = Rc<RefCell<Vec<String>>>;

/// The app's field.
#[derive(Clone, Copy)]
pub(super) struct Field {
    pub(super) id: ElementId,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
}

/// The driver with the app of the module docs, at rest.
pub(super) struct Window {
    pub(super) fixture: Fixture<WindowsInput>,
    target: ElementId,
    field: Field,
    seen: Seen,
    pub(super) now_ns: i64,
}

fn note(seen: &Seen) -> impl Fn(String) + 'static {
    let seen = Rc::clone(seen);
    move |line| seen.borrow_mut().push(line)
}

/// A box that writes down what it gets, with the text cursor and a claim of F5.
fn target(cx: &mut BuildCx, seen: &Seen) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(TARGET_DP),
        height: Dimension::Dp(TARGET_DP),
        ..LayoutStyle::default()
    });
    cx.set_cursor(e, Cursor::Text);
    let pressed = signal(false);
    cx.bind_visual(e, move || {
        let level = if pressed.get() { 200 } else { 10 };
        Visual::default().background(Rgba(level, 10, 10, 255))
    });
    let tapped = note(seen);
    cx.on_tap(e, move || tapped("tap".into()));
    let press = note(seen);
    cx.on_press_change(e, move |down| {
        pressed.set(down);
        press(format!("press {down}"));
    });
    let hover = note(seen);
    cx.on_hover_change(e, move |inside| hover(format!("hover {inside}")));
    let secondary = note(seen);
    cx.on_secondary_click_at(e, move |x, y| secondary(format!("secondary {x} {y}")));
    let scroll = note(seen);
    cx.on_scroll_input(e, Axis::Vertical, move |input| {
        scroll(match input {
            AxisScroll::Step { delta_dp } => format!("step {delta_dp}"),
            _ => "other".into(),
        });
        true
    });
    let back = note(seen);
    cx.on_back(e, signal(true), move |event| {
        assert_eq!(event, BackEvent::Invoked);
        back("back".into());
        true
    });
    e
}

/// A text field below the target, a masked secret one when `secret`.
fn field(cx: &mut BuildCx, secret: bool) -> Field {
    const INK: Rgba = Rgba(20, 20, 20, 255);
    let (buffer, kind) = if secret {
        (
            EditBuffer::new_secret(),
            InputKind::Secret { revealed: false },
        )
    } else {
        (EditBuffer::new(""), InputKind::Text)
    };
    let buffer = signal(buffer);
    let config = InputConfig::new(kind, EnterAction::Done, false, Capitalize::None);
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(id, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(TARGET_DP),
            ..Offsets::default()
        },
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(FIELD_DP),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        id,
        buffer,
        move || secret,
        || true,
        || EditColors::new(INK, INK, INK),
    );
    cx.text_input(id, TextInputConfig::new(editable, buffer, move || config));
    Field {
        id,
        buffer,
        focus: cx.env().focus,
    }
}

/// The window, with no focus.
pub(super) fn window() -> Window {
    window_with(false)
}

/// The window with a password field, which has the focus.
pub(super) fn password_window() -> Window {
    let mut window = window_with(true);
    window.focus_field();
    window
}

fn window_with(secret: bool) -> Window {
    let seen = Seen::default();
    let made: Rc<Cell<Option<(ElementId, Field)>>> = Rc::default();
    let (log, kept) = (Rc::clone(&seen), Rc::clone(&made));
    let config = AppConfig::new(move || {
        let (log, kept) = (Rc::clone(&log), Rc::clone(&kept));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Percent(100.0),
                height: Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            let item = target(cx, &log);
            let field = field(cx, secret);
            cx.set_children(root, &[item, field.id]);
            let shortcut = note(&log);
            cx.on_shortcut(root, Key::Char('a'), ALT, move || {
                shortcut("shortcut".into());
            });
            let claimed = note(&log);
            cx.on_key(item, move |event| {
                let f5 = event.key == Key::F(5);
                if f5 {
                    claimed(format!("f5 at {:#x}", event.code.usage()));
                }
                f5
            });
            kept.set(Some((item, field)));
            root
        }
    });
    let fixture = fixture_with(fonts(), config, FIELD_KEYS, WindowsInput::new());
    let (target, field) = made.get().expect("the root was built");
    Window {
        fixture,
        target,
        field,
        seen,
        now_ns: T,
    }
}

impl Window {
    /// What the app wrote down since the last call, taken.
    pub(super) fn seen(&self) -> Vec<String> {
        self.seen.take()
    }

    /// The next time, 10 ms after the last.
    fn step_time(&mut self) -> i64 {
        self.now_ns += 10_000_000;
        self.now_ns
    }

    /// A sample of `pointer_type` at `at`, now.
    pub(super) fn sample(&mut self, pointer_type: i32, (x_px, y_px): (f32, f32)) -> PointerInput {
        PointerInput {
            pointer_type,
            x_px,
            y_px,
            client_px: (1000.0, 1000.0),
            time_ns: self.step_time(),
        }
    }

    /// The pointer message `msg` of Windows' pointer `id` with `flags`, and its samples.
    pub(super) fn pointer_samples(
        &mut self,
        msg: u32,
        (id, flags): (u16, u16),
        samples: &[PointerInput],
    ) -> Option<NextWake> {
        let wparam = usize::from(id) | usize::from(flags) << 16;
        let message = pointer(msg, wparam, 0).expect("a pointer message");
        let now_ns = self.now_ns;
        self.fixture.driver.pointer(message, samples, now_ns)
    }

    /// The pointer message `msg` with one sample of `pointer_type` at `at`.
    pub(super) fn pointer(
        &mut self,
        msg: u32,
        (id, flags): (u16, u16),
        pointer_type: i32,
        at: (f32, f32),
    ) -> Option<NextWake> {
        let sample = self.sample(pointer_type, at);
        self.pointer_samples(msg, (id, flags), &[sample])
    }

    /// One wheel notch away from the user at `at`, three lines of 16 dp.
    pub(super) fn wheel_notch(&mut self, (x, y): (i16, i16)) -> Option<NextWake> {
        const WM_MOUSEWHEEL: u32 = 0x020A;
        let words = |low: i16, high: i16| {
            usize::from(low.cast_unsigned()) | usize::from(high.cast_unsigned()) << 16
        };
        let message = wheel(WM_MOUSEWHEEL, words(0, 120), words(x, y).cast_signed())
            .expect("a wheel message");
        let settings = WheelSettings {
            units: 3,
            page_px: 600.0,
            scale: 1.0,
        };
        let now_ns = self.step_time();
        let origin = ScreenPoint::default();
        self.fixture.driver.wheel(message, settings, origin, now_ns)
    }

    /// The key message `msg` of the virtual key `virtual_key` at `scan_code`, with `mods`.
    pub(super) fn key(
        &mut self,
        msg: u32,
        (virtual_key, scan_code): (u16, u8),
        mods: Modifiers,
    ) -> KeyAnswer {
        let lparam = 1 | isize::from(scan_code) << 16;
        let message = key(msg, usize::from(virtual_key), lparam).expect("a key message");
        let base = char::from_u32(u32::from(virtual_key)).map(|c| c.to_ascii_lowercase());
        let now_ns = self.step_time();
        self.fixture.driver.key(message, mods, base, now_ns)
    }

    /// The character message `msg` of `unit`, with `mods`.
    pub(super) fn character(&mut self, msg: u32, unit: u16, mods: Modifiers) -> Option<KeyAnswer> {
        let now_ns = self.step_time();
        let wparam = usize::from(unit);
        self.fixture.driver.character(msg, wparam, 1, mods, now_ns)
    }

    /// The app's own code, and what the driver does after a call into it.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        let now_ns = self.now_ns;
        let _ = self.fixture.driver.input(false, now_ns);
    }

    /// Gives the field the focus.
    pub(super) fn focus_field(&mut self) {
        self.focus(self.field.id);
    }

    /// Gives the target the focus: its key claim hears the keys.
    pub(super) fn focus_target(&mut self) {
        self.focus(self.target);
    }

    fn focus(&mut self, id: ElementId) {
        let focus = self.field.focus;
        self.app(|| focus.set(Some(id)));
    }

    /// The field's text.
    pub(super) fn text(&mut self) -> String {
        let buffer = self.field.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }
}
