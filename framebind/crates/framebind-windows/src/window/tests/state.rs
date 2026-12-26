//! One window's state: what its client is told, when Windows is called, and the close path.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};

use framebind_host::driver::DISPATCH_PANIC_EXIT_CODE;
use framebind_host::host::Log;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::{heap, lines, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::super::input::{InputAnswer, InputMessage, InputReads, PointerReading, Readings};
use super::super::state::*;
use super::super::*;
use crate::background::AppMove;
use crate::clipboard::CLIP_TIMER_ID;
use crate::event_loop::TimerSetting;
use crate::messages::window::{
    WM_ACTIVATE, WM_CANCELMODE, WM_DPICHANGED, WM_ENDSESSION, WM_KILLFOCUS, WM_QUERYENDSESSION,
    WM_SIZE, WindowRect,
};
use crate::vsync::VsyncNews;

/// One thing that happened, in order: a call of the client, or a call of Windows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Event(WindowEvent),
    ClientClosed,
    Timer(TimerSetting),
    AskTick,
    Place(WindowRect),
    Show(ShowAs),
    EndVsync,
    Destroy,
    CheckTimer(u32),
    Erase(usize, Rgba),
    Input,
    Cursor(u16),
    Title(bool),
}

/// What happened in a test, shared by the client and the calls.
struct Record {
    steps: RefCell<Vec<Step>>,
    window: RefCell<Weak<WindowState<FakeCalls>>>,
    /// The client's answers, the first given first; then nothing changes.
    answers: RefCell<Vec<Answer>>,
    /// A message Windows sends back from inside `place`, `show` or `destroy`.
    sent_back: Cell<Option<(u32, usize, isize)>>,
    /// A message that arrives while the client runs.
    inside: Cell<Option<(u32, usize, isize)>>,
    panics: Cell<bool>,
    close_panics: Cell<bool>,
    news: Cell<VsyncNews>,
    timer_works: Cell<bool>,
    check_timer_works: Cell<bool>,
    rect: Cell<[i32; 4]>,
    /// What the client says to paint the background with.
    page: Cell<Option<Rgba>>,
    /// The cursor the client asks for, and whether it takes an input message.
    cursor: Cell<framebind_core::Cursor>,
    takes_input: Cell<bool>,
    /// The title bar the client asks for.
    title: Cell<Option<bool>>,
    /// The energy saver's notice the fake reads at a power broadcast's address.
    power: Cell<Option<[u8; crate::settings::POWER_SETTING_BYTES]>>,
}

impl Record {
    fn push(&self, step: Step) {
        self.steps.borrow_mut().push(step);
    }

    /// A call that sends messages back: the window's client is free, and takes one at once.
    fn send_back(&self, step: Step) {
        self.push(step);
        let window = self.window.borrow().upgrade();
        let free = window.is_none_or(|window| window.is_client_free());
        assert!(free, "Windows was called while the client ran: {step:?}");
        // Only `DestroyWindow` sends `WM_DESTROY`.
        let destroys = matches!(self.sent_back.get(), Some((WM_DESTROY, ..)));
        if !destroys || step == Step::Destroy {
            self.send(&self.sent_back);
        }
    }

    fn send(&self, message: &Cell<Option<(u32, usize, isize)>>) {
        let window = self.window.borrow().upgrade();
        if let (Some((msg, wparam, lparam)), Some(window)) = (message.take(), window) {
            let _ = window.message(msg, wparam, lparam);
        }
    }

    fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.steps.borrow_mut())
    }
}

struct FakeCalls(Rc<Record>);

impl WindowCalls for FakeCalls {
    fn now_ns(&self) -> i64 {
        7
    }

    fn set_timer(&self, setting: TimerSetting) -> bool {
        self.0.push(Step::Timer(setting));
        self.0.timer_works.get()
    }

    fn set_check_timer(&self, delay_ms: u32) -> bool {
        self.0.push(Step::CheckTimer(delay_ms));
        self.0.check_timer_works.get()
    }

    fn erase(&self, context: usize, color: Rgba) {
        self.0.push(Step::Erase(context, color));
    }

    fn ask_tick(&self) {
        self.0.push(Step::AskTick);
    }

    fn vsync_news(&self) -> VsyncNews {
        self.0.news.replace(VsyncNews::Nothing)
    }

    fn end_vsync(&self) {
        self.0.push(Step::EndVsync);
    }

    fn power_setting(&self, _lparam: isize) -> Option<[u8; crate::settings::POWER_SETTING_BYTES]> {
        self.0.power.get()
    }

    fn suggested_rect(&self, _lparam: isize) -> [i32; 4] {
        self.0.rect.get()
    }

    fn place(&self, rect: WindowRect) {
        self.0.send_back(Step::Place(rect));
    }

    fn show(&self, how: ShowAs) {
        self.0.send_back(Step::Show(how));
    }

    fn destroy(&self) {
        self.0.send_back(Step::Destroy);
    }

    fn set_cursor(&self, system_cursor: u16) {
        self.0.push(Step::Cursor(system_cursor));
    }

    fn set_title_dark(&self, dark: bool) {
        self.0.push(Step::Title(dark));
    }
}

/// Windows' answers about the input: a mouse at (40, 30) on a client area at (10, 10).
impl InputReads for FakeCalls {
    fn pointer_readings(&self, id: u16, _history: bool, into: &mut Readings) {
        if id == 1 {
            into.push(PointerReading {
                pointer_type: 4,
                flags: 0x0002,
                at: crate::messages::ScreenPoint { x_px: 40, y_px: 30 },
                ..PointerReading::default()
            });
        }
    }

    fn client_origin(&self) -> Option<crate::messages::ScreenPoint> {
        Some(crate::messages::ScreenPoint { x_px: 10, y_px: 10 })
    }

    fn mouse_is_pointer(&self) -> bool {
        true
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

struct FakeClient(Rc<Record>);

impl WindowClient for FakeClient {
    fn event(&mut self, event: WindowEvent, now_ns: i64) -> Answer {
        assert_eq!(now_ns, 7, "the frame clock's time");
        self.0.push(Step::Event(event));
        self.0.send(&self.0.inside);
        assert!(!self.0.panics.get(), "the client panics");
        let mut answers = self.0.answers.borrow_mut();
        if answers.is_empty() {
            return Answer::new(NextWake::Unchanged, WindowAsk::Nothing);
        }
        answers.remove(0)
    }

    fn background(&self) -> Option<Rgba> {
        self.0.page.get()
    }

    fn input(&mut self, _message: InputMessage, now_ns: i64) -> InputAnswer {
        assert_eq!(now_ns, 7, "the frame clock's time");
        self.0.push(Step::Input);
        self.0.send(&self.0.inside);
        let mut answers = self.0.answers.borrow_mut();
        let answer = if answers.is_empty() {
            Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
        } else {
            answers.remove(0)
        };
        InputAnswer {
            taken: self.0.takes_input.get(),
            answer,
        }
    }

    fn cursor(&self) -> framebind_core::Cursor {
        self.0.cursor.get()
    }

    fn title_dark(&self) -> Option<bool> {
        self.0.title.get()
    }

    fn close(self: Box<Self>) -> i32 {
        self.0.push(Step::ClientClosed);
        assert!(!self.0.close_panics.get(), "the close panics");
        3
    }
}

type Window = Rc<WindowState<FakeCalls>>;

/// A window at scale 1 whose client was told nothing so far.
fn window() -> (Window, Rc<Record>, Arc<Mutex<Vec<String>>>) {
    let record = Rc::new(Record {
        steps: RefCell::new(Vec::with_capacity(1_024)),
        window: RefCell::new(Weak::new()),
        answers: RefCell::default(),
        sent_back: Cell::new(None),
        inside: Cell::new(None),
        panics: Cell::new(false),
        close_panics: Cell::new(false),
        news: Cell::new(VsyncNews::Nothing),
        timer_works: Cell::new(true),
        check_timer_works: Cell::new(true),
        rect: Cell::new([0; 4]),
        page: Cell::new(None),
        cursor: Cell::new(framebind_core::Cursor::Default),
        takes_input: Cell::new(true),
        title: Cell::new(None),
        power: Cell::new(None),
    });
    let (logged, log) = recording_log();
    let log: Log = Arc::new(log);
    let client = Box::new(FakeClient(Rc::clone(&record)));
    let window = WindowState::new(client, FakeCalls(Rc::clone(&record)), log, 96);
    let window = Rc::new(window);
    *record.window.borrow_mut() = Rc::downgrade(&window);
    (window, record, logged)
}

fn sized(width_px: u32, height_px: u32, scale: f32) -> Step {
    Step::Event(WindowEvent::Sized(Viewport {
        width_px,
        height_px,
        scale,
    }))
}

/// The `lparam` of a client size.
const fn sides(width: isize, height: isize) -> isize {
    height << 16 | width
}

const RESTORED: usize = 0;
const MINIMIZED: usize = 1;
/// The close path. [`DESTROYED`] is the part of it for a window that Windows destroys already.
const CLOSED: [Step; 5] = [
    Step::Show(ShowAs::Hidden),
    Step::ClientClosed,
    Step::Timer(TimerSetting::Cancel),
    Step::EndVsync,
    Step::Destroy,
];
const DESTROYED: [Step; 3] = [
    Step::ClientClosed,
    Step::Timer(TimerSetting::Cancel),
    Step::EndVsync,
];

#[test]
fn a_size_reaches_the_client_once() {
    let (window, record, _) = window();
    for _ in 0..2 {
        let answered = window.message(WM_SIZE, RESTORED, sides(800, 600));
        assert_eq!(answered, Some(0));
    }
    assert_eq!(record.take(), [sized(800, 600, 1.0)]);
}

#[test]
fn minimising_and_returning_move_the_app() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    window.message(WM_SIZE, MINIMIZED, 0);
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    let moved = |to| Step::Event(WindowEvent::Moved(to));
    assert_eq!(
        record.take(),
        [
            sized(800, 600, 1.0),
            moved(AppMove::ToBackground),
            moved(AppMove::ToFront),
        ]
    );
}

#[test]
fn a_suggested_rect_resizes_once() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    record.take();
    record.rect.set([10, 20, 1_210, 920]);
    // `SetWindowPos` sends the new size back before it returns.
    record
        .sent_back
        .set(Some((WM_SIZE, RESTORED, sides(1_184, 861))));
    assert_eq!(window.message(WM_DPICHANGED, 144 << 16 | 144, 1), Some(0));
    let place = Step::Place(WindowRect {
        left_px: 10,
        top_px: 20,
        width_px: 1_200,
        height_px: 900,
    });
    assert_eq!(record.take(), [place, sized(1_184, 861, 1.5)]);
}

#[test]
fn a_scale_with_no_new_size_is_told() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    record.take();
    // An address that cannot be read gives no rectangle: the window stays where it is.
    window.message(WM_DPICHANGED, 192 << 16 | 192, 1);
    assert_eq!(record.take(), [sized(800, 600, 2.0)]);
}

#[test]
fn a_refused_dpi_changes_nothing() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    record.take();
    for dpi in [0, 23, 96 << 16 | 144] {
        assert_eq!(window.message(WM_DPICHANGED, dpi, 1), Some(0), "{dpi:#x}");
    }
    assert_eq!(record.take(), []);
}

#[test]
fn windows_is_called_after_the_client_returned() {
    let (window, record, _) = window();
    let show = Answer::new(NextWake::Vsync, WindowAsk::Show(ShowAs::Shown));
    record.answers.borrow_mut().push(show);
    // `ShowWindow` sends a size back; `Record::send_back` sees that the client is free.
    record
        .sent_back
        .set(Some((WM_SIZE, RESTORED, sides(640, 480))));
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    assert_eq!(
        record.take(),
        [
            sized(800, 600, 1.0),
            Step::AskTick,
            Step::Timer(TimerSetting::Cancel),
            Step::Show(ShowAs::Shown),
            sized(640, 480, 1.0),
        ]
    );
}

#[test]
fn each_way_to_show_reaches_windows() {
    let (window, record, _) = window();
    for how in [ShowAs::Shown, ShowAs::Minimised, ShowAs::Hidden] {
        let show = Answer::new(NextWake::Unchanged, WindowAsk::Show(how));
        record.answers.borrow_mut().push(show);
        window.deliver(WindowEvent::Wake);
        let expected = [Step::Event(WindowEvent::Wake), Step::Show(how)];
        assert_eq!(record.take(), expected, "and the timer is left alone");
    }
}

#[test]
fn a_message_inside_the_client_waits() {
    let (window, record, logged) = window();
    record
        .inside
        .set(Some((WM_SIZE, RESTORED, sides(640, 480))));
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    assert_eq!(record.take(), [sized(800, 600, 1.0), sized(640, 480, 1.0)]);
    assert!(lines(&logged).is_empty());
}

#[test]
fn held_events_keep_the_newest_of_each() {
    let mut held = Held::default();
    let size = |width_px| {
        WindowEvent::Sized(Viewport {
            width_px,
            height_px: 1,
            scale: 1.0,
        })
    };
    let events = [
        WindowEvent::CloseAsked,
        WindowEvent::Tick,
        size(1),
        WindowEvent::Wake,
        WindowEvent::Deadline,
        WindowEvent::Moved(AppMove::ToBackground),
        size(2),
        WindowEvent::Wake,
        WindowEvent::Moved(AppMove::ToFront),
    ];
    events.iter().for_each(|event| held.hold(*event));
    let taken: Vec<WindowEvent> = std::iter::from_fn(|| held.take()).collect();
    assert_eq!(
        taken,
        [
            WindowEvent::Moved(AppMove::ToFront),
            size(2),
            WindowEvent::Wake,
            WindowEvent::Deadline,
            WindowEvent::Tick,
            WindowEvent::CloseAsked,
        ]
    );
}

#[test]
fn the_close_button_only_asks() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_CLOSE, 0, 0), Some(0));
    assert_eq!(record.take(), [Step::Event(WindowEvent::CloseAsked)]);
    assert_eq!(window.exit_code(), None, "the client did not agree");
}

#[test]
fn rendering_stops_before_the_window_goes() {
    let (window, record, _) = window();
    let close = Answer::new(NextWake::Nothing, WindowAsk::Close);
    record.answers.borrow_mut().push(close);
    // `DestroyWindow` sends `WM_DESTROY` back.
    record.sent_back.set(Some((WM_DESTROY, 0, 0)));
    window.message(WM_CLOSE, 0, 0);
    let mut expected = vec![
        Step::Event(WindowEvent::CloseAsked),
        Step::Timer(TimerSetting::Cancel),
    ];
    expected.extend(CLOSED);
    assert_eq!(record.take(), expected);
    assert_eq!(window.exit_code(), Some(3), "the client's code");
    window.close();
    assert_eq!(record.take(), [], "a second close does nothing");
}

#[test]
fn a_window_destroyed_from_outside_stops_rendering() {
    let (window, record, _) = window();
    window.message(WM_DESTROY, 0, 0);
    assert_eq!(record.take(), DESTROYED, "Windows destroys it already");
    assert_eq!(window.exit_code(), Some(3));
}

#[test]
fn an_end_while_the_client_runs_is_kept() {
    // The thread's news is taken when its message comes, so a close that waits must not be lost.
    let (window, record, _) = window();
    record.news.set(VsyncNews::Ended);
    record.inside.set(Some((WM_VSYNC, 0, 0)));
    window.deliver(WindowEvent::Wake);
    let mut expected = vec![Step::Event(WindowEvent::Wake)];
    expected.extend(CLOSED);
    assert_eq!(record.take(), expected);
    assert_eq!(window.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));
}

#[test]
fn a_destroy_while_the_client_runs_is_kept() {
    let (window, record, _) = window();
    record.inside.set(Some((WM_DESTROY, 0, 0)));
    let deadline = Answer::new(NextWake::Deadline { delay_ms: 5 }, WindowAsk::Nothing);
    record.answers.borrow_mut().push(deadline);
    window.deliver(WindowEvent::Wake);
    let mut expected = vec![
        Step::Event(WindowEvent::Wake),
        Step::Timer(TimerSetting::Fire { due_100ns: -50_000 }),
    ];
    // Windows destroys the window already.
    expected.extend(DESTROYED);
    assert_eq!(record.take(), expected);
    assert_eq!(window.exit_code(), Some(3), "the client's code");
    window.deliver(WindowEvent::Wake);
    assert_eq!(record.take(), [], "closed once");
}

#[test]
fn the_sessions_question_closes_nothing() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_QUERYENDSESSION, 0, 0), Some(1));
    // Another app refused.
    assert_eq!(window.message(WM_ENDSESSION, 0, 0), Some(0));
    assert_eq!(record.take(), []);
}

#[test]
fn the_client_hears_of_the_sessions_end() {
    let (window, record, _) = window();
    let soon = Answer::new(NextWake::Deadline { delay_ms: 0 }, WindowAsk::Nothing);
    record.answers.borrow_mut().push(soon);
    assert_eq!(window.message(WM_ENDSESSION, 1, 0), Some(0));
    let told = [
        Step::Event(WindowEvent::SessionEnded),
        Step::Timer(TimerSetting::Fire { due_100ns: -1 }),
    ];
    assert_eq!(record.take(), told, "told before the answer");
    assert_eq!(window.exit_code(), None, "the loop closes it");
}

#[test]
fn a_sessions_end_while_the_client_runs_comes_last() {
    let (window, record, _) = window();
    record.inside.set(Some((WM_ENDSESSION, 1, 0)));
    window.deliver(WindowEvent::Wake);
    let told = [WindowEvent::Wake, WindowEvent::SessionEnded].map(Step::Event);
    assert_eq!(record.take(), told);
    let mut held = Held::default();
    held.hold(WindowEvent::SessionEnded);
    held.hold(WindowEvent::CloseAsked);
    let order: Vec<WindowEvent> = std::iter::from_fn(|| held.take()).collect();
    assert_eq!(order, [WindowEvent::CloseAsked, WindowEvent::SessionEnded]);
}

#[test]
fn a_closed_window_passes_everything_on() {
    let (window, record, _) = window();
    window.close();
    record.take();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    window.message(WM_CLOSE, 0, 0);
    window.deliver(WindowEvent::Wake);
    assert_eq!(record.take(), [], "the client is gone");
}

#[test]
fn a_panic_in_a_handler_closes_once() {
    let (window, record, logged) = window();
    record.panics.set(true);
    let answered = window.guarded("wnd_proc", |window| {
        window.message(WM_SIZE, RESTORED, sides(800, 600))
    });
    assert_eq!(answered, None);
    assert_eq!(lines(&logged), ["panic=wnd_proc"]);
    let mut expected = vec![sized(800, 600, 1.0)];
    expected.extend(CLOSED);
    assert_eq!(record.take(), expected);
    assert_eq!(window.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));
    window.close();
    assert_eq!(record.take(), []);
}

#[test]
fn a_panicking_close_still_destroys_the_window() {
    let (window, record, logged) = window();
    record.close_panics.set(true);
    window.close();
    assert_eq!(record.take(), CLOSED);
    assert_eq!(lines(&logged), ["panic=window_close"]);
    assert_eq!(window.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));
}

#[test]
fn a_tick_message_needs_a_tick() {
    // Any process of the session can post the message.
    let (window, record, _) = window();
    assert_eq!(window.message(WM_VSYNC, 0, 0), Some(0));
    assert_eq!(record.take(), []);
    record.news.set(VsyncNews::Tick);
    window.message(WM_VSYNC, usize::MAX, -1);
    assert_eq!(record.take(), [Step::Event(WindowEvent::Tick)]);
}

#[test]
fn an_ended_vsync_thread_closes_the_window() {
    let (window, record, _) = window();
    record.news.set(VsyncNews::Ended);
    window.message(WM_VSYNC, 0, 0);
    assert_eq!(record.take(), CLOSED);
    assert_eq!(window.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));
}

#[test]
fn a_refused_timer_closes_the_window() {
    let (window, record, logged) = window();
    let deadline = NextWake::Deadline { delay_ms: 5 };
    let answer = Answer::new(deadline, WindowAsk::Nothing);
    record.answers.borrow_mut().push(answer);
    record.timer_works.set(false);
    window.deliver(WindowEvent::Wake);
    assert_eq!(lines(&logged), ["start_error=EventLoop"]);
    assert_eq!(window.exit_code(), Some(LOOP_FAILED_EXIT_CODE));
}

#[test]
fn other_messages_go_to_windows() {
    let (window, record, _) = window();
    // WM_NULL, WM_PAINT, WM_GETTEXT, WM_NCCREATE and the messages beside the window's own.
    for msg in [0, 0x000F, 0x000D, 0x0081, WM_VSYNC + 1, u32::MAX] {
        assert_eq!(window.message(msg, 0, 1), None, "{msg:#x}");
    }
    // A size that is about another window (SIZE_MAXHIDE).
    assert_eq!(window.message(WM_SIZE, 4, 0), None);
    assert_eq!(record.take(), []);
}

#[test]
fn a_tick_makes_no_heap_operation() {
    let (window, record, _) = window();
    let ops = heap::ops_here(|| {
        for _ in 0..100 {
            record.news.set(VsyncNews::Tick);
            window.guarded("wnd_proc", |window| window.message(WM_VSYNC, 0, 0));
        }
    });
    assert_eq!(ops, 0);
}

const PAGE: Rgba = Rgba(250, 248, 245, 255);

#[test]
fn the_background_is_painted_while_the_client_asks() {
    let (window, record, _) = window();
    assert_eq!(
        window.message(WM_ERASEBKGND, 77, 0),
        None,
        "nothing told yet"
    );
    record.page.set(Some(PAGE));
    window.deliver(WindowEvent::Wake);
    assert_eq!(window.message(WM_ERASEBKGND, 77, 0), Some(1));
    record.page.set(None);
    window.deliver(WindowEvent::Wake);
    assert_eq!(
        window.message(WM_ERASEBKGND, 77, 0),
        None,
        "a frame covers it"
    );
    assert_eq!(
        record.take(),
        [
            Step::Event(WindowEvent::Wake),
            Step::Erase(77, PAGE),
            Step::Event(WindowEvent::Wake),
        ]
    );
}

#[test]
fn an_erase_while_the_client_runs_paints_the_kept_colour() {
    let (window, record, _) = window();
    record.page.set(Some(PAGE));
    window.deliver(WindowEvent::Wake);
    record.page.set(None);
    record.inside.set(Some((WM_ERASEBKGND, 5, 0)));
    window.deliver(WindowEvent::Wake);
    assert_eq!(
        record.take(),
        [
            Step::Event(WindowEvent::Wake),
            Step::Event(WindowEvent::Wake),
            Step::Erase(5, PAGE),
        ]
    );
}

#[test]
fn losing_the_focus_tells_the_client_and_windows() {
    let (window, record, _) = window();
    const WA_ACTIVE: usize = 1;
    assert_eq!(window.message(WM_KILLFOCUS, 0, 0), None);
    assert_eq!(window.message(WM_CANCELMODE, 0, 0), None);
    assert_eq!(window.message(WM_ACTIVATE, 0, 0), None);
    assert_eq!(window.message(WM_ACTIVATE, WA_ACTIVE, 0), None);
    assert_eq!(record.take(), [Step::Event(WindowEvent::InputLost); 3]);
}

#[test]
fn only_the_check_timer_reaches_the_client() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_TIMER, CHECK_TIMER_ID, 0), Some(0));
    // The clipboard's timer is the window's own, and no other timer is the window's.
    assert_eq!(window.message(WM_TIMER, CLIP_TIMER_ID, 0), Some(0));
    assert_eq!(window.message(WM_TIMER, CLIP_TIMER_ID + 1, 0), None);
    assert_eq!(record.take(), [Step::Event(WindowEvent::Check)]);
}

#[test]
fn a_check_answer_sets_its_timer() {
    let (window, record, _) = window();
    let again = Answer::new(NextWake::Unchanged, WindowAsk::CheckIn { delay_ms: 100 });
    record.answers.borrow_mut().push(again);
    window.deliver(WindowEvent::Check);
    assert_eq!(
        record.take(),
        [Step::Event(WindowEvent::Check), Step::CheckTimer(100)]
    );
}

#[test]
fn a_refused_check_timer_closes_the_window() {
    let (window, record, logged) = window();
    record.check_timer_works.set(false);
    window.check_in(100);
    assert_eq!(lines(&logged), ["start_error=EventLoop"]);
    assert_eq!(window.exit_code(), Some(LOOP_FAILED_EXIT_CODE));
}

#[test]
fn held_input_ends_before_the_wake() {
    let mut held = Held::default();
    held.hold(WindowEvent::Wake);
    held.hold(WindowEvent::Check);
    held.hold(WindowEvent::InputLost);
    held.hold(WindowEvent::InputLost);
    assert_eq!(held.take(), Some(WindowEvent::InputLost));
    assert_eq!(held.take(), Some(WindowEvent::Wake));
    assert_eq!(held.take(), Some(WindowEvent::Check));
    assert_eq!(held.take(), None);
}

/// A key message, as the window decodes it.
fn key_message() -> InputMessage {
    let message = crate::messages::key::key(0x0100, 0x09, 1).expect("a key");
    InputMessage::Key {
        message,
        mods: framebind_core::Modifiers::default(),
        base: None,
    }
}

const WM_SETCURSOR: u32 = 0x0020;
/// `WM_SETCURSOR`'s `lparam` over the client area, and over the caption.
const OVER_CLIENT: isize = 1;
const OVER_CAPTION: isize = 2;
const ARROW: u16 = 32512;
const BEAM: u16 = 32513;

#[test]
fn an_input_message_is_answered_as_the_client_says() {
    let (window, record, _) = window();
    assert_eq!(window.input(key_message()), Some(0));
    record.takes_input.set(false);
    assert_eq!(window.input(key_message()), None, "to Windows");
    assert_eq!(record.take(), [Step::Input, Step::Input]);
}

#[test]
fn an_input_answer_is_carried_out() {
    let (window, record, _) = window();
    record
        .answers
        .borrow_mut()
        .push(Answer::new(NextWake::Vsync, WindowAsk::Close));
    let _ = window.input(key_message());
    let mut expected = vec![
        Step::Input,
        Step::AskTick,
        Step::Timer(TimerSetting::Cancel),
    ];
    expected.extend(CLOSED);
    assert_eq!(record.take(), expected);
}

#[test]
fn the_cursor_shows_over_the_client_area_only() {
    let (window, record, _) = window();
    record.cursor.set(framebind_core::Cursor::Text);
    let _ = window.input(key_message());
    record.take();
    assert_eq!(window.message(WM_SETCURSOR, 0, OVER_CLIENT), Some(1));
    assert_eq!(record.take(), [Step::Cursor(BEAM)]);
    assert_eq!(
        window.message(WM_SETCURSOR, 0, OVER_CAPTION),
        None,
        "Windows' own"
    );
    assert!(record.take().is_empty());
}

#[test]
fn a_new_cursor_shows_at_once_while_the_pointer_is_inside() {
    let (window, record, _) = window();
    window.message(WM_SETCURSOR, 0, OVER_CLIENT);
    assert_eq!(record.take(), [Step::Cursor(ARROW)]);
    record.cursor.set(framebind_core::Cursor::Text);
    let _ = window.input(key_message());
    assert_eq!(record.take(), [Step::Input, Step::Cursor(BEAM)]);
    let _ = window.input(key_message());
    assert_eq!(record.take(), [Step::Input], "unchanged");
    // The mouse leaves the window: a later change waits until it is back.
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    window.message(WM_POINTERLEAVE, MOUSE_HOVER, 0);
    record.take();
    record.cursor.set(framebind_core::Cursor::Pointer);
    let _ = window.input(key_message());
    assert_eq!(record.take(), [Step::Input]);
}

const WM_POINTERUPDATE: u32 = 0x0245;
const WM_POINTERUP: u32 = 0x0247;
const WM_POINTERLEAVE: u32 = 0x024A;
/// The `wparam` of the mouse's message (pointer 1, in range), and of a pointer Windows does not
/// know (pointer 9).
const MOUSE_HOVER: usize = 1 | 0x0002 << 16;
const UNKNOWN_HOVER: usize = 9 | 0x0002 << 16;

#[test]
fn the_cursor_is_set_on_a_hover_with_no_cursor_message() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    record.take();
    window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    assert_eq!(record.take(), [Step::Input, Step::Cursor(ARROW)]);
    window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    assert_eq!(record.take(), [Step::Input], "set already");
    record.cursor.set(framebind_core::Cursor::Text);
    window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    assert_eq!(record.take(), [Step::Input, Step::Cursor(BEAM)]);
}

#[test]
fn another_pointers_leave_keeps_the_mouse_inside() {
    let (window, record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    window.message(WM_POINTERLEAVE, UNKNOWN_HOVER, 0);
    record.take();
    record.cursor.set(framebind_core::Cursor::Text);
    let _ = window.input(key_message());
    assert_eq!(record.take(), [Step::Input, Step::Cursor(BEAM)]);
}

#[test]
fn a_lift_while_the_client_runs_ends_the_input() {
    let (window, record, _) = window();
    record.inside.set(Some((WM_POINTERUP, MOUSE_HOVER, 0)));
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    let steps = record.take();
    assert_eq!(steps.first(), Some(&sized(800, 600, 1.0)));
    assert!(
        steps.contains(&Step::Event(WindowEvent::InputLost)),
        "the press ends: {steps:?}"
    );
    assert!(!steps.contains(&Step::Input), "the lift was not told");
}

#[test]
fn a_pointer_message_reaches_the_client_once_it_has_a_size() {
    let (window, record, _) = window();
    let answer = window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
    assert_eq!(answer, Some(0), "every pointer message is answered");
    assert!(record.take().is_empty(), "no size: not told");
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    record.take();
    assert_eq!(window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0), Some(0));
    assert_eq!(record.take(), [Step::Input, Step::Cursor(ARROW)]);
    // A pointer Windows does not know of: a message another process made up.
    assert_eq!(window.message(WM_POINTERUPDATE, UNKNOWN_HOVER, 0), Some(0));
    assert!(record.take().is_empty());
}

#[test]
fn input_while_the_client_runs_goes_to_windows() {
    let (window, record, _) = window();
    // A key message sent while the client takes the size.
    record.inside.set(Some((0x0100, 0x09, 1)));
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    assert_eq!(
        record.take(),
        [sized(800, 600, 1.0)],
        "the key was not told"
    );
    assert!(window.is_client_free());
}

#[test]
fn an_input_message_makes_no_heap_operation() {
    let (window, _record, _) = window();
    window.message(WM_SIZE, RESTORED, sides(800, 600));
    let _ = window.input(key_message());
    // The record keeps its room: nothing is taken from it here.
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        window.message(WM_POINTERUPDATE, MOUSE_HOVER, 0);
        window.message(0x0100, 0x09, 1);
    });
    assert_eq!(ops, 0);
}

const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

#[test]
fn a_session_lock_moves_the_app_and_its_end_brings_it_back() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_WTSSESSION_CHANGE, 7, 0), Some(0));
    assert_eq!(window.message(WM_WTSSESSION_CHANGE, 8, 0), Some(0));
    let moved = |to| Step::Event(WindowEvent::Moved(to));
    assert_eq!(
        record.take(),
        [moved(AppMove::ToBackground), moved(AppMove::ToFront)]
    );
}

#[test]
fn a_deactivation_moves_the_app_only_for_an_app_that_asked() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_ACTIVATE, 0, 0), None);
    assert_eq!(window.message(WM_ACTIVATE, 1, 0), None, "active again");
    assert_eq!(record.take(), [Step::Event(WindowEvent::InputLost)]);
    window.mask_on_focus_loss(true);
    assert_eq!(window.message(WM_ACTIVATE, 0, 0), None, "Windows' too");
    assert_eq!(window.message(WM_ACTIVATE, 1, 0), None);
    assert_eq!(
        record.take(),
        [
            Step::Event(WindowEvent::Moved(AppMove::ToBackground)),
            Step::Event(WindowEvent::InputLost),
            Step::Event(WindowEvent::Moved(AppMove::ToFront)),
        ]
    );
}

#[test]
fn the_text_size_message_is_a_setting_change_answered_here() {
    let (window, record, _) = window();
    assert_eq!(
        window.message(crate::settings::WM_TEXT_SCALE, 0, 0),
        Some(0)
    );
    assert_eq!(record.take(), [Step::Event(WindowEvent::SettingsChanged)]);
}

/// A `POWERBROADCAST_SETTING` of the energy saver with `value`.
fn saver_notice(value: u32) -> [u8; crate::settings::POWER_SETTING_BYTES] {
    let mut bytes = [0u8; crate::settings::POWER_SETTING_BYTES];
    bytes[..16].copy_from_slice(&crate::settings::POWER_SAVING_STATUS_BYTES);
    bytes[16..20].copy_from_slice(&4u32.to_le_bytes());
    bytes[20..].copy_from_slice(&value.to_le_bytes());
    bytes
}

#[test]
fn the_energy_saver_broadcast_is_told_only_when_it_changes() {
    const WM_POWERBROADCAST: u32 = 0x0218;
    const PBT_POWERSETTINGCHANGE: usize = 0x8013;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    let (window, record, _) = window();
    let notice = |value| {
        record.power.set(Some(saver_notice(value)));
        window.message(WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE, 0x1234)
    };
    assert_eq!(notice(0), Some(1), "answered TRUE");
    assert_eq!(
        record.take(),
        [],
        "the notice right after the registration is silent"
    );
    assert_eq!(notice(0), Some(1));
    assert_eq!(record.take(), [], "the same value");
    assert_eq!(notice(1), Some(1));
    assert_eq!(record.take(), [Step::Event(WindowEvent::SettingsChanged)]);
    assert_eq!(notice(7), Some(1));
    assert_eq!(record.take(), [], "a malformed value is refused");
    record.power.set(None);
    assert_eq!(
        window.message(WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE, 0),
        Some(1)
    );
    assert_eq!(record.take(), [], "an unreadable address is refused");
    assert_eq!(
        window.message(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC, 0),
        None
    );
    assert_eq!(
        record.take(),
        [],
        "the resume is the clipboard's, not a setting"
    );
}

#[test]
fn a_setting_change_is_told_and_goes_on_to_windows() {
    let (window, record, _) = window();
    assert_eq!(window.message(WM_SETTINGCHANGE, 0, 0x1234), None);
    assert_eq!(record.take(), [Step::Event(WindowEvent::SettingsChanged)]);
}

#[test]
fn the_title_bar_is_set_once_the_client_returned_and_once_per_change() {
    let (window, record, _) = window();
    record.title.set(Some(true));
    window.deliver(WindowEvent::Wake);
    window.deliver(WindowEvent::Wake);
    record.title.set(Some(false));
    window.deliver(WindowEvent::Wake);
    let wake = Step::Event(WindowEvent::Wake);
    assert_eq!(
        record.take(),
        [wake, Step::Title(true), wake, wake, Step::Title(false)]
    );
}

#[test]
fn settings_and_low_memory_held_run_before_the_wake() {
    let mut held = Held::default();
    held.hold(WindowEvent::Wake);
    held.hold(WindowEvent::LowMemory);
    held.hold(WindowEvent::SettingsChanged);
    held.hold(WindowEvent::SettingsChanged);
    assert_eq!(held.take(), Some(WindowEvent::SettingsChanged), "once");
    assert_eq!(held.take(), Some(WindowEvent::LowMemory));
    assert_eq!(held.take(), Some(WindowEvent::Wake));
    assert_eq!(held.take(), None);
}
