//! The window's clipboard over a fake clipboard: the formats a copy places, the delayed render,
//! the clear at its deadline and its timer, what another app's copy and the close do, and that
//! the host's copy of the text is wiped.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use framebind_core::PlatformRequest;
use framebind_core::image::Zeroizing;
use framebind_test::free_spy::watch;

use super::super::requests::{ClipAnswers, ClipRequests};
use super::super::service::ClipboardService;
use super::super::*;

const OURS: isize = 0x1234;
const OTHER: isize = 0x9999;
/// The clipboard's clock at the copy, in ns.
const T0: i64 = 5_000_000_000;
/// `SENSITIVE_CLIP_MS` in ns.
const SIXTY_S: i64 = 60_000_000_000;
/// A secret no other code holds, as a `'static` literal so the test keeps no heap copy of it.
const SECRET: &str = "hunter2-marker";

/// What the fake clipboard was asked, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Open,
    Empty,
    Close,
    Place(Format),
    Read,
    Timer(Option<u32>),
    Pause(u32),
}

/// The clipboard as the fake keeps it.
#[derive(Default)]
struct Board {
    owner: isize,
    sequence: u32,
    formats: Vec<Format>,
    /// The text on the clipboard, rendered.
    text: Option<Vec<u16>>,
}

/// A clipboard that writes down what it is asked and sends the window's messages back the way
/// Windows does: `EmptyClipboard` of our clip sends `WM_DESTROYCLIPBOARD`, a read of our clip
/// not rendered sends `WM_RENDERFORMAT`.
struct FakePort {
    asked: RefCell<Vec<Asked>>,
    board: RefCell<Board>,
    now_ns: Cell<i64>,
    can_open: Cell<bool>,
    can_set_timer: Cell<bool>,
    /// A format `SetClipboardData` refuses.
    refused: Cell<Option<Format>>,
    /// What `GetClipboardOwner` and `GetClipboardSequenceNumber` say, in place of the board's.
    reports: Cell<Option<(isize, u32)>>,
    /// What `InSendMessageEx` answers: [`ISMEX_SEND`] while another app's call sends.
    in_send: Cell<u32>,
    /// How far `CloseClipboard` moves the sequence number, as Windows does after a change.
    close_moves: Cell<u32>,
    /// How many of the next opens fail, before `can_open` answers again.
    busy_opens: Cell<u32>,
    window: RefCell<Weak<ClipboardService>>,
}

impl FakePort {
    fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut self.asked.borrow_mut())
    }

    fn ask(&self, asked: Asked) {
        self.asked.borrow_mut().push(asked);
    }

    /// Sends the window `msg`, as Windows would from inside the call that runs.
    fn send(&self, msg: u32, wparam: usize) {
        let window = self.window.borrow().upgrade();
        if let Some(window) = window {
            assert!(window.message(msg, wparam, self), "a clipboard message");
        }
    }

    /// Another app copies `text`: our clip, if it was ours, is gone.
    fn other_copies(&self) {
        let ours = self.board.borrow().owner == OURS;
        if ours {
            // Another process's `EmptyClipboard` sends it from its thread.
            self.in_send.set(ISMEX_SEND);
            self.send(WM_DESTROYCLIPBOARD, 0);
            self.in_send.set(0);
        }
        let mut board = self.board.borrow_mut();
        *board = Board {
            owner: OTHER,
            sequence: board.sequence + 2,
            formats: vec![Format::Text],
            text: Some(vec![u16::from(b'x')]),
        };
    }

    fn formats(&self) -> Vec<Format> {
        self.board.borrow().formats.clone()
    }
}

impl ClipboardPort for FakePort {
    fn window(&self) -> isize {
        OURS
    }

    fn now_ns(&self) -> i64 {
        self.now_ns.get()
    }

    fn open(&self) -> bool {
        self.ask(Asked::Open);
        let busy = self.busy_opens.get();
        if busy > 0 {
            self.busy_opens.set(busy - 1);
            return false;
        }
        self.can_open.get()
    }

    fn empty(&self) -> bool {
        self.ask(Asked::Empty);
        if self.board.borrow().owner == OURS {
            self.send(WM_DESTROYCLIPBOARD, 0);
        }
        let mut board = self.board.borrow_mut();
        *board = Board {
            owner: OURS,
            sequence: board.sequence + 1,
            ..Board::default()
        };
        true
    }

    fn close(&self) {
        self.ask(Asked::Close);
        self.board.borrow_mut().sequence += self.close_moves.get();
    }

    fn report(&self) -> (isize, u32) {
        let board = self.board.borrow();
        self.reports.get().unwrap_or((board.owner, board.sequence))
    }

    fn place(&self, format: Format, text: &[u8]) -> bool {
        self.ask(Asked::Place(format));
        if self.refused.get() == Some(format) {
            return false;
        }
        let mut board = self.board.borrow_mut();
        board.sequence += 1;
        board
            .formats
            .retain(|&kept| kept != Format::TextLater || format != Format::Text);
        board.formats.push(format);
        if format == Format::Text {
            let (_, units) = text_units(text).expect("UTF-8");
            let mut units: Vec<u16> = units.collect();
            units.pop();
            board.text = Some(units);
        }
        true
    }

    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>> {
        self.ask(Asked::Read);
        let unrendered = {
            let board = self.board.borrow();
            board.text.is_none() && board.formats.contains(&Format::TextLater)
        };
        if unrendered {
            self.send(WM_RENDERFORMAT, CF_UNICODETEXT as usize);
        }
        let board = self.board.borrow();
        paste_text(board.text.as_deref()?)
    }

    fn set_timer(&self, delay_ms: Option<u32>) -> bool {
        self.ask(Asked::Timer(delay_ms));
        delay_ms.is_none() || self.can_set_timer.get()
    }

    fn in_send(&self) -> u32 {
        self.in_send.get()
    }

    fn pause(&self, ms: u32) {
        self.ask(Asked::Pause(ms));
    }
}

/// A window's clipboard over a fake one that opens, at `T0`.
fn window() -> (Rc<ClipboardService>, FakePort) {
    let service = Rc::new(ClipboardService::new(OURS));
    let port = FakePort {
        asked: RefCell::default(),
        board: RefCell::default(),
        now_ns: Cell::new(T0),
        can_open: Cell::new(true),
        can_set_timer: Cell::new(true),
        refused: Cell::new(None),
        reports: Cell::new(None),
        in_send: Cell::new(0),
        close_moves: Cell::new(0),
        busy_opens: Cell::new(0),
        window: RefCell::new(Rc::downgrade(&service)),
    };
    (service, port)
}

fn copy(text: &str, sensitive: bool, serial: u64) -> ClipRequests {
    let mut requests = ClipRequests::default();
    let kept = requests.take(
        PlatformRequest::Copy {
            text: text.to_owned(),
            sensitive,
            serial,
        },
        None,
    );
    assert!(kept.is_none());
    requests
}

fn clear(serial: u64) -> ClipRequests {
    ClipRequests {
        clear: Some(serial),
        ..ClipRequests::default()
    }
}

fn paste() -> ClipRequests {
    ClipRequests {
        paste: Some(None),
        ..ClipRequests::default()
    }
}

/// The text a paste reads, as a `String`.
fn pasted(answers: ClipAnswers) -> Option<String> {
    answers
        .pasted
        .map(|pasted| String::from_utf16(&pasted.units).expect("UTF-16"))
}

/// The window with our sensitive clip of serial 1 on the clipboard.
fn with_a_secret() -> (Rc<ClipboardService>, FakePort) {
    let (window, port) = window();
    let answers = window.serve(copy("secret", true, 1), &port);
    assert_eq!(answers.copied, Some(1));
    port.take();
    (window, port)
}

#[test]
fn a_sensitive_copy_places_the_three_formats() {
    let (window, port) = window();
    let answers = window.serve(copy("secret", true, 1), &port);
    assert_eq!(answers.copied, Some(1));
    assert_eq!(
        port.take(),
        [
            Asked::Open,
            Asked::Empty,
            Asked::Place(Format::ExcludeFromMonitors),
            Asked::Place(Format::NoHistory),
            Asked::Place(Format::NoCloud),
            Asked::Place(Format::TextLater),
            Asked::Close,
            Asked::Timer(Some(60_000)),
        ]
    );
    assert_eq!(
        port.board.borrow().text,
        None,
        "not rendered before a paste"
    );
}

#[test]
fn a_plain_copy_places_none() {
    let (window, port) = window();
    let answers = window.serve(copy("plain", false, 4), &port);
    assert_eq!(answers.copied, Some(4));
    assert_eq!(port.formats(), [Format::Text], "rendered at once");
    assert_eq!(
        port.take(),
        [
            Asked::Open,
            Asked::Empty,
            Asked::Place(Format::Text),
            Asked::Close
        ]
    );
}

#[test]
fn render_all_formats_renders_nothing_sensitive() {
    let (window, port) = with_a_secret();
    assert!(window.message(WM_RENDERALLFORMATS, 0, &port));
    let asked = port.take();
    assert!(!asked.contains(&Asked::Place(Format::Text)), "{asked:?}");
    assert_eq!(
        asked,
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close],
        "our clip is emptied"
    );
    assert!(port.formats().is_empty());
}

#[test]
fn another_app_pastes_our_secret_from_our_copy() {
    let (window, port) = with_a_secret();
    let answers = window.serve(paste(), &port);
    assert_eq!(pasted(answers).as_deref(), Some("secret"));
    assert!(port.take().contains(&Asked::Place(Format::Text)));
}

#[test]
fn a_rendered_secret_is_still_cleared() {
    let (window, port) = with_a_secret();
    // The render moves the sequence number; the clip stays ours under the new one.
    assert!(window.message(WM_RENDERFORMAT, CF_UNICODETEXT as usize, &port));
    port.take();
    window.serve(clear(1), &port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
}

#[test]
fn another_format_renders_nothing() {
    let (window, port) = with_a_secret();
    assert!(window.message(WM_RENDERFORMAT, 1, &port));
    assert_eq!(port.take(), []);
}

#[test]
fn the_clip_is_cleared_at_its_deadline() {
    let (window, port) = with_a_secret();
    port.now_ns.set(T0 + SIXTY_S - 1);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Timer(Some(1))],
        "a timer early is set again"
    );
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
    assert!(port.formats().is_empty());
}

#[test]
fn an_early_timer_opens_nothing() {
    let (window, port) = with_a_secret();
    // Any process can post our timer's message.
    window.expired(&port);
    assert!(!port.take().contains(&Asked::Open));
}

#[test]
fn a_clip_another_app_took_is_not_cleared() {
    let (window, port) = with_a_secret();
    port.other_copies();
    assert_eq!(port.take(), [Asked::Timer(None)], "the wait ends");
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    window.serve(clear(1), &port);
    assert_eq!(port.take(), []);
    assert_eq!(port.board.borrow().owner, OTHER);
}

#[test]
fn another_apps_copy_wipes_our_text() {
    let (window, port) = window();
    window.serve(copy(SECRET, true, 1), &port);
    let ((), freed) = watch(SECRET, || port.other_copies());
    assert_eq!(freed, 0, "wiped before it was freed");
    let ((), freed) = watch(SECRET, || drop(window));
    assert_eq!(freed, 0);
}

#[test]
fn a_cleared_secret_is_wiped() {
    let (window, port) = window();
    window.serve(copy(SECRET, true, 1), &port);
    let (_, freed) = watch(SECRET, || window.serve(clear(1), &port));
    assert_eq!(freed, 0);
}

#[test]
fn a_closed_clipboard_copies_nothing() {
    let (window, port) = window();
    port.can_open.set(false);
    let (answers, freed) = watch(SECRET, || window.serve(copy(SECRET, true, 1), &port));
    assert_eq!(answers.copied, None);
    assert_eq!(freed, 0, "the refused copy's text is wiped");
    assert_eq!(port.take(), [Asked::Open]);
}

#[test]
fn a_refused_format_empties_the_clipboard() {
    let (window, port) = window();
    port.refused.set(Some(Format::NoCloud));
    let (answers, freed) = watch(SECRET, || window.serve(copy(SECRET, true, 1), &port));
    assert_eq!(answers.copied, None, "not confirmed: a cut keeps its text");
    assert_eq!(freed, 0);
    let asked = port.take();
    assert!(
        !asked.contains(&Asked::Place(Format::TextLater)),
        "{asked:?}"
    );
    assert_eq!(asked[asked.len() - 2..], [Asked::Empty, Asked::Close]);
}

#[test]
fn a_secret_under_another_owner_is_refused() {
    let (window, port) = window();
    // Windows reports a sequence number of 0 to a process that may not read it.
    port.reports.set(Some((OURS, 0)));
    FAILED_STEP.with(|failed| failed.set(None));
    let answers = window.serve(copy("secret", true, 1), &port);
    assert_eq!(answers.copied, None);
    assert_eq!(port.take().last(), Some(&Asked::Close));
    assert!(port.formats().is_empty(), "emptied in the same open");
    assert_eq!(
        FAILED_STEP.with(std::cell::Cell::take),
        Some(("refused: the report does not name our window", 0)),
        "the machine tests' record names the step"
    );
}

#[test]
fn an_unreadable_clip_waits_for_the_return() {
    let (window, port) = with_a_secret();
    port.can_open.set(false);
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Timer(Some(FIRST_RETRY_MS))],
        "never blind: tried again later"
    );
    port.can_open.set(true);
    window.returned(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
}

#[test]
fn a_busy_clipboard_is_tried_again_until_it_clears() {
    let (window, port) = with_a_secret();
    port.can_open.set(false);
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(port.take(), [Asked::Open, Asked::Timer(Some(100))]);
    // Each try that finds it busy waits twice as long, up to 5 s.
    for wait_ms in [200, 400, 800, 1_600, 3_200, 5_000] {
        window.expired(&port);
        assert_eq!(port.take(), [Asked::Open, Asked::Timer(Some(wait_ms))]);
    }
    // At the cap the timer, which repeats, is left as it is.
    window.expired(&port);
    assert_eq!(port.take(), [Asked::Open]);
    port.can_open.set(true);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
    assert!(port.formats().is_empty(), "cleared");
}

#[test]
fn the_tries_end_once_the_clip_is_another_apps() {
    let (window, port) = with_a_secret();
    port.can_open.set(false);
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    port.take();
    port.can_open.set(true);
    port.reports.set(Some((OTHER, 77)));
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Close, Asked::Timer(None)],
        "read, left, and no timer"
    );
    assert!(!port.formats().is_empty(), "not cleared: not ours");
}

#[test]
fn the_close_tries_a_busy_clipboard_five_times() {
    let (window, port) = with_a_secret();
    port.busy_opens.set(3);
    window.exiting(&port);
    assert_eq!(
        port.take(),
        [
            Asked::Open,
            Asked::Pause(20),
            Asked::Open,
            Asked::Pause(20),
            Asked::Open,
            Asked::Pause(20),
            Asked::Open,
            Asked::Empty,
            Asked::Timer(None),
            Asked::Close,
        ]
    );
}

#[test]
fn the_close_gives_up_after_five_tries() {
    let (window, port) = with_a_secret();
    port.can_open.set(false);
    window.exiting(&port);
    let asked = port.take();
    assert_eq!(asked.iter().filter(|&&a| a == Asked::Open).count(), 5);
    assert_eq!(asked.iter().filter(|&&a| a == Asked::Pause(20)).count(), 4);
    assert_eq!(asked.last(), Some(&Asked::Timer(None)));
}

#[test]
fn render_all_formats_tries_a_busy_clipboard_again() {
    let (window, port) = with_a_secret();
    port.busy_opens.set(1);
    assert!(window.message(WM_RENDERALLFORMATS, 0, &port));
    assert_eq!(
        port.take(),
        [
            Asked::Open,
            Asked::Pause(20),
            Asked::Open,
            Asked::Empty,
            Asked::Timer(None),
            Asked::Close,
        ]
    );
}

#[test]
fn a_posted_destroy_keeps_the_clip_and_its_clear() {
    let (window, port) = with_a_secret();
    // Posted: neither inside our own empty nor sent by another thread.
    assert!(window.message(WM_DESTROYCLIPBOARD, 0, &port));
    assert_eq!(port.take(), [], "the timer stays");
    assert!(window.holds_text());
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
}

#[test]
fn a_plain_copy_s_text_is_wiped_once_placed() {
    let (window, port) = window();
    let (answers, freed) = watch(SECRET, || window.serve(copy(SECRET, false, 1), &port));
    assert_eq!(answers.copied, Some(1));
    assert_eq!(freed, 0, "wiped before it was freed");
    assert!(
        !window.holds_text(),
        "the host keeps no copy of a plain clip"
    );
}

#[test]
fn exit_clears_a_sensitive_clip_still_ours() {
    let (window, port) = with_a_secret();
    window.exiting(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close]
    );
}

#[test]
fn exit_wipes_a_plain_clip_it_leaves() {
    let (window, port) = window();
    window.serve(copy(SECRET, false, 1), &port);
    port.take();
    let ((), freed) = watch(SECRET, || window.exiting(&port));
    assert_eq!(freed, 0);
    assert_eq!(port.take(), [], "a plain clip stays on the clipboard");
}

#[test]
fn a_refused_timer_clears_at_once() {
    let (window, port) = window();
    port.can_set_timer.set(false);
    window.serve(copy("secret", true, 1), &port);
    let asked = port.take();
    assert_eq!(
        asked[asked.len() - 4..],
        [
            Asked::Timer(Some(60_000)),
            Asked::Open,
            Asked::Empty,
            Asked::Close
        ]
    );
    assert!(port.formats().is_empty());
}

#[test]
fn a_second_sensitive_copy_moves_the_timer() {
    let (window, port) = with_a_secret();
    port.now_ns.set(T0 + 1_000_000_000);
    window.serve(copy("other", true, 2), &port);
    assert_eq!(port.take().last(), Some(&Asked::Timer(Some(60_000))));
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Timer(Some(1_000))],
        "the first deadline is gone"
    );
}

#[test]
fn a_paste_reads_in_one_open() {
    let (window, port) = window();
    port.other_copies();
    port.take();
    assert_eq!(pasted(window.serve(paste(), &port)).as_deref(), Some("x"));
    assert_eq!(port.take(), [Asked::Open, Asked::Read, Asked::Close]);
    port.can_open.set(false);
    assert_eq!(pasted(window.serve(paste(), &port)), None);
}

#[test]
fn the_clear_comes_before_the_copy() {
    let (window, port) = with_a_secret();
    let mut requests = clear(1);
    requests.copy = copy("plain", false, 2).copy;
    let answers = window.serve(requests, &port);
    assert_eq!(answers.copied, Some(2));
    assert_eq!(
        port.take(),
        [
            Asked::Open,
            Asked::Empty,
            Asked::Timer(None),
            Asked::Close,
            Asked::Open,
            Asked::Empty,
            Asked::Place(Format::Text),
            Asked::Close,
        ]
    );
}

#[test]
fn a_clip_never_rendered_is_cleared_at_its_deadline() {
    let (window, port) = window();
    // Windows moves the sequence number when the clipboard closes, not at `SetClipboardData`.
    port.close_moves.set(1);
    window.serve(copy("secret", true, 1), &port);
    port.take();
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    assert_eq!(
        port.take(),
        [Asked::Open, Asked::Empty, Asked::Timer(None), Asked::Close],
        "ours under the number it has after the close"
    );
    assert!(port.formats().is_empty(), "cleared");
}

#[test]
fn the_clear_names_its_steps() {
    let (window, port) = window();
    port.close_moves.set(1);
    CLEAR_TRACE.with(|trace| trace.borrow_mut().clear());
    window.serve(copy("secret", true, 1), &port);
    port.now_ns.set(T0 + SIXTY_S);
    window.expired(&port);
    let trace = CLEAR_TRACE.with(|trace| trace.take());
    let starts: Vec<&str> = trace
        .iter()
        .map(|line| line.split(':').next().unwrap_or(""))
        .collect();
    assert_eq!(
        starts,
        ["copy", "copy", "timer", "decide", "empty"],
        "{trace:?}"
    );
    assert!(!trace.iter().any(|line| line.contains("secret")), "no text");
}
