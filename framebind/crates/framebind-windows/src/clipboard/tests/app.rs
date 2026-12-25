//! The clipboard through the Windows input and the driver to an app with a field: the input
//! keeps the app's requests, a cut deletes only once the copy is confirmed, and a paste goes
//! only into the field that had the focus when the app asked for it.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::image::Zeroizing;
use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, ElementId, EnterAction, InputConfig, InputKind,
    LayoutStyle, Rgba, Signal, TextInputConfig, clipboard_cut, clipboard_paste, signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::ShellInput;
use framebind_host::driver::testing::{self, Fixture};
use framebind_host::testing::heap;
use framebind_test::free_spy::watch;
use framebind_text::{EditBuffer, TextStyle};

use super::super::requests::{ClipAnswers, Pasted, tell_app};
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;

const INK: Rgba = Rgba(0, 0, 0, 255);
const NOW_NS: i64 = 1_000_000_000;

/// An app with two fields, the first focused.
struct FieldApp {
    fixture: Fixture<WindowsInput>,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
    /// The second field and its buffer.
    other: (ElementId, Signal<EditBuffer>),
}

/// What the root hands back to the test.
type Parts = (
    Signal<EditBuffer>,
    Signal<Option<ElementId>>,
    ElementId,
    Signal<EditBuffer>,
);

impl FieldApp {
    fn new() -> FieldApp {
        let kept: Rc<Cell<Option<Parts>>> = Rc::default();
        let out = Rc::clone(&kept);
        let config = AppConfig::new(move || {
            let out = Rc::clone(&out);
            move |cx: &mut BuildCx| {
                let buffer = signal(EditBuffer::new("cut me"));
                let other_buffer = signal(EditBuffer::new("other"));
                let first = field(cx, buffer);
                let second = field(cx, other_buffer);
                let root = cx.element();
                cx.set_children(root, &[first, second]);
                let focus = cx.env().focus;
                focus.set(Some(first));
                out.set(Some((buffer, focus, second, other_buffer)));
                root
            }
        });
        let fixture = testing::fixture_with(fonts(), config, FIELD_KEYS, WindowsInput::new());
        let (buffer, focus, second, other_buffer) = kept.get().expect("the root was built");
        FieldApp {
            fixture,
            buffer,
            focus,
            other: (second, other_buffer),
        }
    }

    /// Runs `f` in the app, then takes its requests as the driver does after a call.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.fixture.driver.input(false, NOW_NS);
    }

    fn text(&mut self) -> String {
        self.text_of(self.buffer)
    }

    fn text_of(&mut self, buffer: Signal<EditBuffer>) -> String {
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    fn focused(&self) -> Option<ElementId> {
        self.fixture.driver.core.focused_element()
    }

    fn tell(&mut self, answers: ClipAnswers) -> bool {
        tell_app(&mut self.fixture.driver.core, answers)
    }
}

/// A one-line text field over `buffer`.
fn field(cx: &mut BuildCx, buffer: Signal<EditBuffer>) -> ElementId {
    let id = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(id, || LayoutStyle {
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        id,
        buffer,
        || false,
        || true,
        || EditColors::new(INK, INK, INK),
    );
    let config = || InputConfig::new(InputKind::Text, EnterAction::Done, false, Capitalize::None);
    cx.text_input(
        id,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(config),
            on_action: None,
            on_menu: None,
        },
    );
    id
}

fn units(text: &str) -> Zeroizing<Vec<u16>> {
    Zeroizing::new(text.encode_utf16().collect())
}

#[test]
fn a_cut_deletes_after_confirmation() {
    let mut window = FieldApp::new();
    let buffer = window.buffer;
    window.app(|| {
        buffer.update(EditBuffer::select_all);
        clipboard_cut(buffer);
    });
    let requests = std::mem::take(&mut window.fixture.driver.shell_input.clipboard);
    let copy = requests.copy.expect("the cut's copy is kept");
    assert_eq!(*copy.text, *b"cut me");
    assert_eq!(window.text(), "cut me", "kept until the copy is confirmed");
    let confirmed = ClipAnswers {
        copied: Some(copy.serial),
        pasted: None,
    };
    assert!(window.tell(confirmed));
    assert_eq!(window.text(), "");
}

#[test]
fn a_cut_not_confirmed_keeps_its_text() {
    let mut window = FieldApp::new();
    let buffer = window.buffer;
    window.app(|| {
        buffer.update(EditBuffer::select_all);
        clipboard_cut(buffer);
    });
    let requests = std::mem::take(&mut window.fixture.driver.shell_input.clipboard);
    let serial = requests.copy.expect("kept").serial;
    // Another serial, or none: the clipboard did not take this copy.
    window.tell(ClipAnswers {
        copied: Some(serial + 1),
        pasted: None,
    });
    window.tell(ClipAnswers::default());
    assert_eq!(window.text(), "cut me");
}

#[test]
fn a_paste_goes_only_to_its_field() {
    let mut window = FieldApp::new();
    window.app(clipboard_paste);
    let target = window
        .fixture
        .driver
        .shell_input
        .clipboard
        .paste
        .take()
        .expect("the paste is kept");
    assert!(target.is_some());
    assert_eq!(target, window.focused(), "for the field with the focus");
    let focus = window.focus;
    let (second, other_buffer) = window.other;
    window.app(|| focus.set(Some(second)));
    assert_eq!(window.focused(), Some(second));
    // The focus moved to another field before the text came: it goes nowhere, and is wiped.
    const MARKER: &str = "p\0a\0s\0t\0e\0-\0m\0a\0r\0k\0";
    let pasted = Pasted {
        target,
        units: units("paste-mark"),
    };
    let (wanted, freed) = watch(MARKER, || {
        window.tell(ClipAnswers {
            copied: None,
            pasted: Some(pasted),
        })
    });
    assert!(!wanted);
    assert_eq!(freed, 0);
    assert_eq!(window.text(), "cut me");
    assert_eq!(
        window.text_of(other_buffer),
        "other",
        "not into the field with the focus now"
    );
    window.app(|| focus.set(target));
    assert!(window.tell(ClipAnswers {
        copied: None,
        pasted: Some(Pasted {
            target,
            units: units("!"),
        }),
    }));
    assert!(window.text().contains('!'), "into its field");
}

#[test]
fn other_requests_are_let_go() {
    let mut window = FieldApp::new();
    let driver = &mut window.fixture.driver;
    let (input, core) = (&mut driver.shell_input, &mut driver.core);
    input.after_app_call(core);
    assert!(core.next_request().is_none(), "none left in the queue");
    assert!(input.clipboard.is_empty());
}

#[test]
fn an_idle_clipboard_step_makes_no_heap_operation() {
    let mut window = FieldApp::new();
    let driver = &mut window.fixture.driver;
    while driver.core.next_request().is_some() {}
    let _serial = heap::exclusive();
    let (input, core) = (&mut driver.shell_input, &mut driver.core);
    let ops = heap::ops_here(|| {
        input.after_app_call(core);
        let taken = std::mem::take(&mut input.clipboard);
        assert!(taken.is_empty());
    });
    assert_eq!(ops, 0);
}
