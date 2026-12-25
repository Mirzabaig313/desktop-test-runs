//! The window's clipboard over fake calls of Windows: a request is carried out only once the
//! client returned, the client is told what came of it, the clipboard's messages and timer never
//! reach the client, and the close clears a secret before the window goes.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use framebind_core::PlatformRequest;
use framebind_core::image::Zeroizing;
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::super::input::{InputAnswer, InputMessage, InputReads, Readings};
use super::super::state::*;
use super::super::*;
use crate::clipboard::requests::{ClipAnswers, ClipRequests};
use crate::clipboard::{
    CF_UNICODETEXT, CLIP_TIMER_ID, ClipboardPort, Format, PBT_APMRESUMEAUTOMATIC,
    WM_DESTROYCLIPBOARD, WM_POWERBROADCAST, WM_RENDERALLFORMATS, WM_RENDERFORMAT,
};
use crate::event_loop::TimerSetting;
use crate::messages::window::WindowRect;
use crate::vsync::VsyncNews;

const OURS: isize = 0x42;
/// The clipboard's clock at the copy.
const T0: i64 = 1_000;
const SIXTY_S: i64 = 60_000_000_000;

/// What happened, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Event(WindowEvent),
    Taken,
    Told { copied: Option<u64>, pasted: bool },
    ClientClosed,
    Open,
    Empty,
    Close,
    Place(Format),
    ClipTimer(Option<u32>),
    Destroy,
    Input,
}

#[derive(Default)]
struct Record {
    steps: RefCell<Vec<Step>>,
    window: RefCell<Weak<WindowState<Calls>>>,
    /// What the client hands over at its next take.
    requests: RefCell<ClipRequests>,
    /// The request the app makes when it takes the next input message, as a shortcut does.
    shortcut: RefCell<Option<PlatformRequest>>,
    /// The clipboard's owner: ours after our empty.
    owner: Cell<isize>,
    now_ns: Cell<i64>,
}

impl Record {
    fn push(&self, step: Step) {
        self.steps.borrow_mut().push(step);
    }

    fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.steps.borrow_mut())
    }

    fn window(&self) -> Rc<WindowState<Calls>> {
        self.window.borrow().upgrade().expect("the window")
    }
}

struct Calls(Rc<Record>);

impl WindowCalls for Calls {
    fn now_ns(&self) -> i64 {
        7
    }
    fn set_timer(&self, _setting: TimerSetting) -> bool {
        true
    }
    fn set_check_timer(&self, _delay_ms: u32) -> bool {
        true
    }
    fn erase(&self, _context: usize, _color: Rgba) {}
    fn ask_tick(&self) {}
    fn vsync_news(&self) -> VsyncNews {
        VsyncNews::Nothing
    }
    fn end_vsync(&self) {}
    fn suggested_rect(&self, _lparam: isize) -> [i32; 4] {
        [0; 4]
    }
    fn place(&self, _rect: WindowRect) {}
    fn show(&self, _how: ShowAs) {}
    fn destroy(&self) {
        self.0.push(Step::Destroy);
    }
    fn set_cursor(&self, _system_cursor: u16) {}
    fn clipboard(&self) -> &dyn ClipboardPort {
        self
    }
}

impl ClipboardPort for Calls {
    fn window(&self) -> isize {
        OURS
    }
    fn now_ns(&self) -> i64 {
        self.0.now_ns.get()
    }
    fn open(&self) -> bool {
        self.0.push(Step::Open);
        true
    }
    /// Sends `WM_DESTROYCLIPBOARD` back, as Windows does: the client must be free.
    fn empty(&self) -> bool {
        self.0.push(Step::Empty);
        let window = self.0.window();
        assert!(window.is_client_free(), "emptied while the client ran");
        if self.0.owner.replace(OURS) == OURS {
            assert_eq!(window.message(WM_DESTROYCLIPBOARD, 0, 0), Some(0));
        }
        true
    }
    fn close(&self) {
        self.0.push(Step::Close);
    }
    fn report(&self) -> (isize, u32) {
        (self.0.owner.get(), 9)
    }
    fn place(&self, format: Format, _text: &[u8]) -> bool {
        self.0.push(Step::Place(format));
        true
    }
    fn read_text(&self) -> Option<Zeroizing<Vec<u16>>> {
        Some(Zeroizing::new(vec![0x61]))
    }
    fn set_timer(&self, delay_ms: Option<u32>) -> bool {
        self.0.push(Step::ClipTimer(delay_ms));
        true
    }
    /// Every message here comes from this thread, as a posted one would.
    fn in_send(&self) -> u32 {
        0
    }
    fn pause(&self, _ms: u32) {}
}

/// No pointer and no setting: the tests here send key messages only.
impl InputReads for Calls {
    fn pointer_readings(&self, _id: u16, _history: bool, _into: &mut Readings) {}
    fn client_origin(&self) -> Option<crate::messages::ScreenPoint> {
        None
    }
    fn mouse_is_pointer(&self) -> bool {
        false
    }
    fn message_position(&self) -> crate::messages::ScreenPoint {
        crate::messages::ScreenPoint::default()
    }
    fn modifiers(&self) -> framebind_core::Modifiers {
        framebind_core::Modifiers::default()
    }
    fn base_character(&self, _virtual_key: u16) -> Option<char> {
        None
    }
    fn wheel_units(&self, _horizontal: bool) -> u32 {
        3
    }
}

struct Client(Rc<Record>);

impl WindowClient for Client {
    fn event(&mut self, event: WindowEvent, _now_ns: i64) -> Answer {
        self.0.push(Step::Event(event));
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    /// Takes the message, making the shortcut's request when one is set.
    fn input(&mut self, _message: InputMessage, _now_ns: i64) -> InputAnswer {
        self.0.push(Step::Input);
        if let Some(request) = self.0.shortcut.take() {
            ask(&self.0, request);
        }
        InputAnswer {
            taken: true,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    fn take_clipboard(&mut self) -> ClipRequests {
        self.0.push(Step::Taken);
        std::mem::take(&mut *self.0.requests.borrow_mut())
    }

    fn clipboard_answers(&mut self, answers: ClipAnswers, _now_ns: i64) -> Answer {
        self.0.push(Step::Told {
            copied: answers.copied,
            pasted: answers.pasted.is_some(),
        });
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    fn close(self: Box<Self>) -> i32 {
        self.0.push(Step::ClientClosed);
        0
    }
}

fn window() -> (Rc<WindowState<Calls>>, Rc<Record>) {
    let record = Rc::new(Record::default());
    record.now_ns.set(T0);
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let client = Box::new(Client(Rc::clone(&record)));
    let window = Rc::new(WindowState::new(client, Calls(Rc::clone(&record)), log, 96));
    *record.window.borrow_mut() = Rc::downgrade(&window);
    (window, record)
}

fn ask(record: &Record, request: PlatformRequest) {
    let kept = record.requests.borrow_mut().take(request, None);
    assert!(kept.is_none());
}

fn copy(sensitive: bool) -> PlatformRequest {
    PlatformRequest::Copy {
        text: "secret".to_owned(),
        sensitive,
        serial: 5,
    }
}

/// The window with our sensitive clip on the clipboard, the steps taken.
fn with_a_secret() -> (Rc<WindowState<Calls>>, Rc<Record>) {
    let (window, record) = window();
    ask(&record, copy(true));
    window.deliver(WindowEvent::Wake);
    record.take();
    (window, record)
}

#[test]
fn a_copy_is_carried_out_after_the_client_returns() {
    let (window, record) = window();
    ask(&record, copy(false));
    window.deliver(WindowEvent::Wake);
    assert_eq!(
        record.take(),
        [
            Step::Event(WindowEvent::Wake),
            Step::Taken,
            Step::Open,
            Step::Empty,
            Step::Place(Format::Text),
            Step::Close,
            Step::Told {
                copied: Some(5),
                pasted: false
            },
        ]
    );
}

#[test]
fn a_paste_is_told_to_the_client() {
    let (window, record) = window();
    ask(&record, PlatformRequest::Paste);
    window.deliver(WindowEvent::Wake);
    let steps = record.take();
    assert_eq!(
        steps.last(),
        Some(&Step::Told {
            copied: None,
            pasted: true
        })
    );
}

#[test]
fn no_request_opens_nothing() {
    let (window, record) = window();
    window.deliver(WindowEvent::Wake);
    assert_eq!(record.take(), [Step::Event(WindowEvent::Wake), Step::Taken]);
}

#[test]
fn the_clipboard_messages_never_reach_the_client() {
    let (window, record) = with_a_secret();
    for (msg, wparam) in [
        (WM_RENDERFORMAT, CF_UNICODETEXT as usize),
        (WM_DESTROYCLIPBOARD, 0),
        (WM_RENDERALLFORMATS, 0),
        (WM_TIMER, CLIP_TIMER_ID),
    ] {
        assert_eq!(window.message(msg, wparam, 0), Some(0), "{msg:#x}");
    }
    let steps = record.take();
    assert!(
        !steps.iter().any(|step| matches!(step, Step::Event(_))),
        "{steps:?}"
    );
}

#[test]
fn the_wake_from_sleep_checks_the_deadline() {
    let (window, record) = with_a_secret();
    record.now_ns.set(T0 + SIXTY_S);
    // Windows' own handling of the message goes on.
    assert_eq!(
        window.message(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC, 0),
        None
    );
    assert_eq!(
        record.take(),
        [Step::Open, Step::Empty, Step::ClipTimer(None), Step::Close]
    );
    assert_eq!(window.message(WM_POWERBROADCAST, 0x000A, 0), None);
    assert_eq!(record.take(), []);
}

#[test]
fn the_close_clears_a_secret_before_the_window_goes() {
    let (window, record) = with_a_secret();
    window.close();
    assert_eq!(
        record.take(),
        [
            Step::ClientClosed,
            Step::Open,
            Step::Empty,
            Step::ClipTimer(None),
            Step::Close,
            Step::Destroy,
        ]
    );
}

/// The key message of a shortcut, Ctrl and the letter `virtual_key`, as the window decodes it.
fn ctrl_key(virtual_key: usize) -> InputMessage {
    let message = crate::messages::key::key(0x0100, virtual_key, 1).expect("a key");
    InputMessage::Key {
        message,
        mods: framebind_core::Modifiers {
            ctrl: true,
            ..framebind_core::Modifiers::default()
        },
        base: None,
    }
}

#[test]
fn ctrl_c_is_served_in_its_own_message_turn() {
    let (window, record) = window();
    *record.shortcut.borrow_mut() = Some(copy(false));
    assert_eq!(window.input(ctrl_key(0x43)), Some(0), "taken");
    let steps = record.take();
    assert_eq!(steps[0], Step::Input);
    assert_eq!(
        steps.last(),
        Some(&Step::Told {
            copied: Some(5),
            pasted: false
        }),
        "copied before the message is answered: {steps:?}"
    );
}

#[test]
fn ctrl_v_is_served_in_its_own_message_turn() {
    let (window, record) = window();
    *record.shortcut.borrow_mut() = Some(PlatformRequest::Paste);
    assert_eq!(window.input(ctrl_key(0x56)), Some(0), "taken");
    let steps = record.take();
    assert_eq!(steps[0], Step::Input);
    assert_eq!(
        steps.last(),
        Some(&Step::Told {
            copied: None,
            pasted: true
        }),
        "pasted before the message is answered: {steps:?}"
    );
}
