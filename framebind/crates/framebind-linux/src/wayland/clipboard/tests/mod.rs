//! The clipboard's decisions over a fake port: what a copy offers, when our clip is cleared and
//! wiped, what a send gets, the paste's one read at a time, and a cut's confirmation through the
//! driver to an app with a field.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::Duration;

use framebind_core::image::Zeroizing;
use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, ElementId, EnterAction, InputConfig, InputKind,
    LayoutStyle, PlatformRequest, Rgba, Signal, TextInputConfig, clipboard_cut, clipboard_paste,
    signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::ShellInput;
use framebind_host::testing::heap;
use framebind_text::{EditBuffer, TextStyle};

use super::*;
use crate::test_support::fixture_of;

mod reader;
mod writer;

#[cfg(target_os = "linux")]
mod machine;

/// The hang guard of a wait on another thread.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// The clock of the tests, in ns: a copy at `T0`.
const T0: i64 = 1_000_000_000;
/// The serial of the seat's last press.
const PRESS: Option<u32> = Some(41);
/// `SENSITIVE_CLIP_MS` in ns.
const SIXTY_S: i64 = 60_000_000_000;

/// What the fake port was asked, in order.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Offer(u64, Vec<&'static str>),
    Withdraw(u64),
    Read,
}

/// A port that writes down what it is asked; a copy needs `can_offer` (a data device), a read
/// `can_read`.
struct FakePort {
    asked: Vec<Asked>,
    can_offer: bool,
    can_read: bool,
}

impl FakePort {
    fn new() -> FakePort {
        FakePort {
            asked: Vec::new(),
            can_offer: true,
            can_read: true,
        }
    }

    fn take(&mut self) -> Vec<Asked> {
        std::mem::take(&mut self.asked)
    }
}

impl ClipboardPort for FakePort {
    fn offer(&mut self, source: u64, kinds: Kinds, _: u32) -> bool {
        if self.can_offer {
            self.asked
                .push(Asked::Offer(source, kinds.types().collect()));
        }
        self.can_offer
    }

    fn withdraw(&mut self, source: u64) {
        self.asked.push(Asked::Withdraw(source));
    }

    fn read(&mut self) -> bool {
        self.asked.push(Asked::Read);
        self.can_read
    }
}

fn copy(text: &str, sensitive: bool, serial: u64) -> PlatformRequest {
    PlatformRequest::Copy {
        text: text.to_owned(),
        sensitive,
        serial,
    }
}

/// `clipboard` after the copy `serial` of `text`, carried out at `T0`.
fn copied(
    clipboard: &mut Clipboard,
    port: &mut FakePort,
    text: &str,
    sensitive: bool,
    serial: u64,
) {
    assert!(
        clipboard
            .take(copy(text, sensitive, serial), None)
            .is_none()
    );
    clipboard.carry_out(port, PRESS, T0);
}

/// A weak handle on the text our source `source` serves, which dies once the text is wiped.
fn served_text(clipboard: &Clipboard, source: u64) -> Weak<Zeroizing<Vec<u8>>> {
    match clipboard.payload(source, Kinds::of(TEXT_TYPES[0])) {
        Some(Payload::Text(text)) => Arc::downgrade(&text),
        _ => panic!("the source serves its text"),
    }
}

const TEXT_WITH_HINT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "x-kde-passwordManagerHint",
];

#[test]
fn a_sensitive_copy_offers_the_hint() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    assert_eq!(port.take(), [Asked::Offer(1, TEXT_WITH_HINT.to_vec())]);
    assert!(matches!(
        clipboard.payload(1, Kinds::of(PASSWORD_HINT_TYPE)),
        Some(Payload::Hint)
    ));
    assert_eq!(Payload::Hint.bytes(), b"secret");
}

#[test]
fn a_plain_copy_offers_no_hint() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hello", false, 1);
    assert_eq!(port.take(), [Asked::Offer(1, TEXT_TYPES.to_vec())]);
    assert!(
        clipboard
            .payload(1, Kinds::of(PASSWORD_HINT_TYPE))
            .is_none()
    );
}

#[test]
fn each_text_type_sends_the_text() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hello", false, 1);
    for mime_type in TEXT_TYPES {
        let payload = clipboard.payload(1, Kinds::of(mime_type));
        assert_eq!(payload.as_ref().map(Payload::bytes), Some(&b"hello"[..]));
    }
}

#[test]
fn a_send_of_another_type_is_refused() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hello", false, 1);
    for mime_type in [
        "image/png",
        "text/html",
        "TEXT/PLAIN",
        "text/plain;charset=UTF-8",
        "",
    ] {
        assert!(
            clipboard.payload(1, Kinds::of(mime_type)).is_none(),
            "{mime_type}"
        );
    }
    // A source that is not our clip's sends nothing.
    assert!(clipboard.payload(2, Kinds::of(TEXT_TYPES[0])).is_none());
}

#[test]
fn a_copy_without_a_data_device_is_refused() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "before", true, 1);
    port.take();
    port.can_offer = false;
    copied(&mut clipboard, &mut port, "after", false, 2);
    // The clip before stays, with its clear.
    assert!(port.take().is_empty());
    let payload = clipboard.payload(1, Kinds::of(TEXT_TYPES[0]));
    assert_eq!(payload.as_ref().map(Payload::bytes), Some(&b"before"[..]));
    assert!(clipboard.timer_change(T0).is_some());
}

#[test]
fn a_copy_before_any_press_is_refused() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "before", true, 1);
    port.take();
    assert!(clipboard.take(copy("after", false, 2), None).is_none());
    clipboard.carry_out(&mut port, None, T0);
    // Nothing offered: the clip before stays, with its clear.
    assert!(port.take().is_empty());
    let payload = clipboard.payload(1, Kinds::of(TEXT_TYPES[0]));
    assert_eq!(payload.as_ref().map(Payload::bytes), Some(&b"before"[..]));
    assert!(clipboard.timer_change(T0).is_some());
}

#[test]
fn a_second_copy_withdraws_the_first() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "first", true, 1);
    let first = served_text(&clipboard, 1);
    copied(&mut clipboard, &mut port, "second", false, 2);
    assert_eq!(
        port.take(),
        [
            Asked::Offer(1, TEXT_WITH_HINT.to_vec()),
            Asked::Offer(2, TEXT_TYPES.to_vec()),
            Asked::Withdraw(1),
        ]
    );
    assert!(first.upgrade().is_none(), "the first clip's text is wiped");
    // The plain copy ended the first's clear.
    assert_eq!(clipboard.timer_change(T0), None);
}

#[test]
fn the_sensitive_clip_is_cleared_after_sixty_seconds() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    port.take();
    assert_eq!(
        clipboard.timer_change(T0),
        Some(TimerSetting::after_ns(SIXTY_S))
    );
    let text = served_text(&clipboard, 1);
    // A timer that fires early leaves it.
    clipboard.expired(&mut port, T0 + SIXTY_S - 1);
    assert!(port.take().is_empty());
    clipboard.expired(&mut port, T0 + SIXTY_S);
    assert_eq!(port.take(), [Asked::Withdraw(1)]);
    assert!(text.upgrade().is_none(), "the clip's text is wiped");
    assert!(clipboard.payload(1, Kinds::of(TEXT_TYPES[0])).is_none());
}

#[test]
fn the_timer_follows_the_deadline_once() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    assert_eq!(clipboard.timer_change(T0), None);
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    assert!(clipboard.timer_change(T0).is_some());
    assert_eq!(clipboard.timer_change(T0), None, "set once");
    clipboard.cancelled(1);
    assert_eq!(clipboard.timer_change(T0), Some(TimerSetting::Cancel));
    assert_eq!(clipboard.timer_change(T0), None);
}

#[test]
fn a_clip_another_client_took_is_left_alone() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    port.take();
    clipboard.cancelled(1);
    clipboard.expired(&mut port, T0 + SIXTY_S);
    assert!(
        clipboard
            .take(PlatformRequest::ClearClipboard { serial: 1 }, None)
            .is_none()
    );
    clipboard.carry_out(&mut port, PRESS, T0 + SIXTY_S);
    clipboard.exiting(&mut port);
    assert!(port.take().is_empty(), "no source of ours to withdraw");
}

#[test]
fn a_cancelled_source_wipes_our_copy() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    let text = served_text(&clipboard, 1);
    // A source of an older copy changes nothing.
    clipboard.cancelled(7);
    assert!(text.upgrade().is_some());
    clipboard.cancelled(1);
    assert!(text.upgrade().is_none(), "the copy's text is wiped");
}

#[test]
fn a_send_in_flight_keeps_the_text() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    let sending = clipboard.payload(1, Kinds::of(TEXT_TYPES[1]));
    let text = served_text(&clipboard, 1);
    clipboard.cancelled(1);
    assert!(text.upgrade().is_some(), "the send still writes it");
    drop(sending);
    assert!(text.upgrade().is_none(), "wiped as the send ends");
}

#[test]
fn core_s_clear_request_clears_the_clip() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 4);
    port.take();
    assert!(clipboard.timer_change(T0).is_some());
    // Another copy's serial leaves it.
    assert!(
        clipboard
            .take(PlatformRequest::ClearClipboard { serial: 3 }, None)
            .is_none()
    );
    clipboard.carry_out(&mut port, PRESS, T0);
    assert!(port.take().is_empty());
    assert!(
        clipboard
            .take(PlatformRequest::ClearClipboard { serial: 4 }, None)
            .is_none()
    );
    clipboard.carry_out(&mut port, PRESS, T0);
    assert_eq!(port.take(), [Asked::Withdraw(1)]);
    // The timer finds nothing pending after it.
    assert_eq!(clipboard.timer_change(T0), Some(TimerSetting::Cancel));
}

#[test]
fn exit_clears_a_sensitive_clip_still_ours() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hunter2", true, 1);
    port.take();
    clipboard.exiting(&mut port);
    assert_eq!(port.take(), [Asked::Withdraw(1)]);
}

#[test]
fn exit_wipes_a_plain_clip_it_leaves() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "hello", false, 1);
    port.take();
    let text = served_text(&clipboard, 1);
    clipboard.exiting(&mut port);
    assert!(port.take().is_empty());
    assert!(text.upgrade().is_none());
}

#[test]
fn an_unset_timer_clears_at_once() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "plain", false, 1);
    port.take();
    clipboard.clear_now(&mut port);
    assert!(port.take().is_empty(), "a plain clip has no clear");
    copied(&mut clipboard, &mut port, "hunter2", true, 2);
    port.take();
    clipboard.clear_now(&mut port);
    assert_eq!(port.take(), [Asked::Withdraw(2)]);
}

#[test]
fn a_second_paste_while_reading_is_refused() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    for _ in 0..2 {
        assert!(clipboard.take(PlatformRequest::Paste, None).is_none());
        clipboard.carry_out(&mut port, PRESS, T0);
    }
    assert_eq!(port.take(), [Asked::Read]);
    assert!(clipboard.read_ended(None));
    assert!(clipboard.take(PlatformRequest::Paste, None).is_none());
    clipboard.carry_out(&mut port, PRESS, T0);
    assert_eq!(port.take(), [Asked::Read]);
}

#[test]
fn a_read_that_cannot_start_blocks_no_paste() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    port.can_read = false;
    assert!(clipboard.take(PlatformRequest::Paste, None).is_none());
    clipboard.carry_out(&mut port, PRESS, T0);
    port.can_read = true;
    assert!(clipboard.take(PlatformRequest::Paste, None).is_none());
    clipboard.carry_out(&mut port, PRESS, T0);
    assert_eq!(port.take(), [Asked::Read, Asked::Read]);
}

#[test]
fn other_requests_are_dropped() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    let back = clipboard.take(PlatformRequest::HideKeyboard, None);
    assert!(matches!(back, Some(PlatformRequest::HideKeyboard)));
    clipboard.carry_out(&mut port, PRESS, T0);
    assert!(port.take().is_empty());
}

#[test]
fn a_paste_asks_for_the_first_text_type() {
    let offer = |types: &[&str]| {
        types
            .iter()
            .fold(Kinds::NONE, |kinds, name| kinds.with(Kinds::of(name)))
    };
    assert_eq!(offer(&TEXT_TYPES).text_type(), Some(TEXT_TYPES[0]));
    assert_eq!(
        offer(&["text/plain", "UTF8_STRING"]).text_type(),
        Some("UTF8_STRING")
    );
    assert_eq!(offer(&["text/plain"]).text_type(), Some("text/plain"));
    assert_eq!(offer(&["image/png", PASSWORD_HINT_TYPE]).text_type(), None);
    assert_eq!(Kinds::NONE.text_type(), None);
    let kinds = offer(&TEXT_WITH_HINT);
    assert_eq!(Kinds::from_bits(kinds.bits()), kinds);
}

#[test]
fn only_our_own_types_confirm_a_copy() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    assert_eq!(clipboard.selection(Some(Kinds::offered(false))), None);
    let ours_and_more = Kinds::offered(false).with(Kinds::of("image/png"));
    let others = [None, Some(Kinds::offered(true)), Some(ours_and_more)];
    for (serial, kinds) in (1..).zip(others) {
        copied(&mut clipboard, &mut port, "cut", false, serial);
        assert_eq!(clipboard.selection(kinds), None, "{kinds:?}");
    }
    copied(&mut clipboard, &mut port, "cut", false, 9);
    assert_eq!(clipboard.selection(Some(Kinds::offered(false))), Some(9));
    assert_eq!(clipboard.selection(Some(Kinds::offered(false))), None);
}

#[test]
fn the_first_selection_after_a_copy_decides() {
    let (mut clipboard, mut port) = (Clipboard::default(), FakePort::new());
    copied(&mut clipboard, &mut port, "cut", false, 9);
    // Another client's selection, then one of our types: the second is not ours to trust.
    assert_eq!(clipboard.selection(Some(Kinds::of("text/html"))), None);
    assert_eq!(clipboard.selection(Some(Kinds::offered(false))), None);
}

const INK: Rgba = Rgba(20, 20, 20, 255);

/// A window with one field holding "cut me", focused.
struct FieldApp {
    fixture: crate::test_support::Fixture,
    buffer: Signal<EditBuffer>,
    focus: Signal<Option<ElementId>>,
}

impl FieldApp {
    fn new() -> FieldApp {
        type Kept = Rc<Cell<Option<(Signal<EditBuffer>, Signal<Option<ElementId>>)>>>;
        let kept: Kept = Rc::default();
        let out = Rc::clone(&kept);
        let config = AppConfig::new(move || {
            let out = Rc::clone(&out);
            move |cx: &mut BuildCx| {
                let buffer = signal(EditBuffer::new("cut me"));
                let id = field(cx, buffer);
                let focus = cx.env().focus;
                focus.set(Some(id));
                out.set(Some((buffer, focus)));
                id
            }
        });
        let fixture = fixture_of(config);
        let (buffer, focus) = kept.get().expect("the root was built");
        FieldApp {
            fixture,
            buffer,
            focus,
        }
    }

    /// Runs `f` in the app, then takes its requests as the driver does after a call.
    fn app(&mut self, f: impl FnOnce()) {
        self.fixture.driver.core.app_mut().update(f);
        self.fixture.driver.input(false, T0);
    }

    fn text(&mut self) -> String {
        let buffer = self.buffer;
        let app = self.fixture.driver.core.app_mut();
        app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    fn clipboard(&mut self) -> &mut Clipboard {
        &mut self.fixture.driver.shell_input.clipboard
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

#[test]
fn a_cut_deletes_after_confirmation() {
    let mut window = FieldApp::new();
    let buffer = window.buffer;
    window.app(|| {
        buffer.update(EditBuffer::select_all);
        clipboard_cut(buffer);
    });
    let mut port = FakePort::new();
    window.clipboard().carry_out(&mut port, PRESS, T0);
    assert_eq!(port.take(), [Asked::Offer(1, TEXT_TYPES.to_vec())]);
    assert_eq!(window.text(), "cut me", "kept until the copy is confirmed");
    let serial = window
        .clipboard()
        .selection(Some(Kinds::offered(false)))
        .expect("our copy's selection");
    let driver = &mut window.fixture.driver;
    assert!(driver.core.copied(i64::try_from(serial).expect("small")));
    assert_eq!(window.text(), "");
}

#[test]
fn a_paste_goes_only_to_its_field() {
    let mut window = FieldApp::new();
    let mut port = FakePort::new();
    window.app(clipboard_paste);
    window.clipboard().carry_out(&mut port, PRESS, T0);
    assert_eq!(port.take(), [Asked::Read]);
    let focused = window.fixture.driver.core.focused_element();
    assert!(focused.is_some());
    assert!(window.clipboard().read_ended(focused));
    // A paste whose field lost the focus during the read goes nowhere.
    window.app(clipboard_paste);
    window.clipboard().carry_out(&mut port, PRESS, T0);
    let focus = window.focus;
    window.app(|| focus.set(None));
    let focused = window.fixture.driver.core.focused_element();
    assert!(!window.clipboard().read_ended(focused));
}

#[test]
fn an_idle_clipboard_step_makes_no_heap_operation() {
    let mut window = FieldApp::new();
    let driver = &mut window.fixture.driver;
    while driver.core.next_request().is_some() {}
    let mut port = FakePort::new();
    let _serial = heap::exclusive();
    let (input, core) = (&mut driver.shell_input, &mut driver.core);
    let ops = heap::ops_here(|| {
        // The shell's one pass over the app's requests, the clipboard's take in it.
        input.after_app_call(core);
        input.clipboard.carry_out(&mut port, PRESS, T0);
        assert_eq!(input.clipboard.timer_change(T0), None);
    });
    assert_eq!(ops, 0);
}
