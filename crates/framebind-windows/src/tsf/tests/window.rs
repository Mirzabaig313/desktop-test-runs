//! The text services through the window's state, over fake calls of Windows and a client of the
//! test app's driver: the focus the app asks for, a key offered before the app hears of it, the
//! framework called only with the client free, a panic in the store, and the close.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use framebind_core::{InputKind, Modifiers};
use framebind_host::driver::DISPATCH_PANIC_EXIT_CODE;
use framebind_host::host::{HostCore, Log};
use framebind_host::testing::{heap, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::super::methods::{end, query_insert, text};
use super::super::store::{StoreCalls, TextStore};
use super::super::{E_FAIL, TextServicesPort, TextWork, TsfFocus};
use super::{TS_LF_READ, Typist, config, typist};
use crate::event_loop::TimerSetting;
use crate::input::keyboard::KeyboardEvents;
use crate::messages::ScreenPoint;
use crate::messages::character::WM_CHAR;
use crate::messages::key::WM_KEYDOWN;
use crate::messages::window::WindowRect;
use crate::tsf_map::lock::Notices;
use crate::tsf_map::lock::{LockAnswer, WholeTextChange};
use crate::vsync::VsyncNews;
use crate::window::input::{InputAnswer, InputMessage, InputReads, Readings};
use crate::window::state::{WindowCalls, WindowState};
use crate::window::{Answer, ShowAs, WM_CLOSE, WindowAsk, WindowClient, WindowEvent};

const WM_MOVE: u32 = 0x0003;
const VK_A: usize = 0x41;
/// A's scan code, as a key message's `lparam` carries it with a repeat count of one.
const A_LPARAM: isize = 1 | 0x1E << 16;

/// What the window asked of Windows and the text services, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The old field's context goes; whether the store served a field to a call back meanwhile.
    LeaveField(bool),
    SetFocus(TsfFocus, bool),
    EndCompositions,
    Notify(Notices),
    Key(bool),
    /// The store answered a call the framework made back into it.
    CalledBack(bool),
    End,
    PostClose,
    Destroy,
}

#[derive(Default)]
pub(super) struct Record {
    steps: RefCell<Vec<Step>>,
    window: RefCell<Weak<WindowState<Calls>>>,
    /// Whether a text service eats the keys offered.
    eat: Cell<bool>,
    /// Whether the framework calls the store back from each call made of it.
    call_back: Cell<bool>,
    /// Whether the client calls the store from inside its next event.
    from_inside: Cell<Option<bool>>,
    /// Whether a key message comes from inside the client's next event, as one a call of the
    /// client's makes Windows send.
    key_inside: Cell<bool>,
    refuse_timer: Cell<bool>,
    /// Whether the framework refuses each move of the focus.
    refuse_focus: Cell<bool>,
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

    /// A call of the framework's back into the store, as a text service's read makes it.
    fn call_back(&self) {
        if self.call_back.get() {
            let answered = self.window().text_store(|_, _| ((), false)).is_some();
            self.push(Step::CalledBack(answered));
        }
    }
}

struct Calls(Rc<Record>);

impl WindowCalls for Calls {
    fn now_ns(&self) -> i64 {
        7
    }
    fn set_timer(&self, _setting: TimerSetting) -> bool {
        !self.0.refuse_timer.get()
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
    fn text_services(&self) -> &dyn TextServicesPort {
        self
    }
    fn post_close(&self) {
        self.0.push(Step::PostClose);
    }
}

impl TextServicesPort for Calls {
    /// Noted only while the framework calls back.
    fn leave_field(&self) {
        if self.0.call_back.get() {
            let served = self
                .0
                .window()
                .text_store(|core, store| (query_insert(core, store, (0, 1)).is_ok(), false));
            self.0.push(Step::LeaveField(served == Some(true)));
        }
    }
    fn set_focus(&self, focus: TsfFocus, fresh: bool) -> bool {
        self.0.push(Step::SetFocus(focus, fresh));
        self.0.call_back();
        !self.0.refuse_focus.get()
    }
    fn end_compositions(&self) {
        self.0.push(Step::EndCompositions);
    }
    fn notify(&self, notices: Notices) {
        self.0.push(Step::Notify(notices));
    }
    fn key(&self, press: bool, _wparam: usize, _lparam: isize) -> bool {
        self.0.push(Step::Key(press));
        self.0.call_back();
        self.0.eat.get()
    }
    fn end(&self) {
        self.0.push(Step::End);
    }
}

/// No pointer and no setting: the tests here send key messages only.
impl InputReads for Calls {
    fn pointer_readings(&self, _id: u16, _history: bool, _into: &mut Readings) {}
    fn client_origin(&self) -> Option<ScreenPoint> {
        None
    }
    fn mouse_is_pointer(&self) -> bool {
        false
    }
    fn message_position(&self) -> ScreenPoint {
        ScreenPoint::default()
    }
    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }
    fn base_character(&self, _virtual_key: u16) -> Option<char> {
        None
    }
    fn wheel_units(&self, _horizontal: bool) -> u32 {
        3
    }
}

/// The test app's driver as the window's client; it asks for a real window to be shown at its
/// first size (`win32`).
pub(super) struct Client {
    pub(super) typist: Rc<RefCell<Typist>>,
    pub(super) record: Rc<Record>,
}

impl WindowClient for Client {
    fn event(&mut self, event: WindowEvent, _now_ns: i64) -> Answer {
        if self.record.key_inside.take() {
            let answer = self.record.window().message(WM_KEYDOWN, VK_A, A_LPARAM);
            assert_eq!(answer, None, "to Windows: the client cannot take it");
        }
        if let Some(asked) = self.record.from_inside.take() {
            let answered = self
                .record
                .window()
                .text_store(|_, _| ((), false))
                .is_some();
            assert!(asked);
            self.record.push(Step::CalledBack(answered));
        }
        let ask = match event {
            WindowEvent::Sized(_) => WindowAsk::Show(ShowAs::Shown),
            _ => WindowAsk::Nothing,
        };
        Answer::new(NextWake::Unchanged, ask)
    }

    fn input(&mut self, message: InputMessage, now_ns: i64) -> InputAnswer {
        let driver = &mut self.typist.borrow_mut().fixture.driver;
        let taken = match message {
            InputMessage::Key {
                message,
                mods,
                base,
            } => driver.key(message, mods, base, now_ns).taken,
            InputMessage::Eaten(message) => driver.eaten(message).taken,
            InputMessage::Character {
                msg,
                wparam,
                lparam,
                mods,
            } => driver
                .character(msg, wparam, lparam, mods, now_ns)
                .is_some_and(|answer| answer.taken),
            _ => false,
        };
        InputAnswer {
            taken,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    fn text_store(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> Option<Answer> {
        let next = self
            .typist
            .borrow_mut()
            .fixture
            .driver
            .store_call(body, now_ns);
        Some(Answer::new(next, WindowAsk::Nothing))
    }

    fn text_focus(&self) -> TsfFocus {
        self.typist
            .borrow()
            .fixture
            .driver
            .shell_input
            .store
            .key_focus()
    }

    fn leaves_text_field(&self) -> bool {
        let typist = self.typist.borrow();
        typist.fixture.driver.shell_input.store.leaves_field()
    }

    fn take_text_work(&mut self, moved: bool) -> TextWork {
        self.typist.borrow_mut().fixture.driver.text_work(moved)
    }

    fn close(self: Box<Self>) -> i32 {
        0
    }
}

struct Rig {
    window: Rc<WindowState<Calls>>,
    record: Rc<Record>,
    typist: Rc<RefCell<Typist>>,
    lines: Arc<std::sync::Mutex<Vec<String>>>,
}

/// A window of the test app with its first field of `kind`.
fn rig(kind: InputKind, text: &str) -> Rig {
    let record = Rc::new(Record::default());
    let typist = Rc::new(RefCell::new(typist(config(kind), text)));
    let (lines, log) = recording_log();
    let errors: Log = Arc::new(log);
    let client = Client {
        typist: Rc::clone(&typist),
        record: Rc::clone(&record),
    };
    let window = Rc::new(WindowState::new(
        Box::new(client),
        Calls(Rc::clone(&record)),
        errors,
        96,
    ));
    *record.window.borrow_mut() = Rc::downgrade(&window);
    Rig {
        window,
        record,
        typist,
        lines,
    }
}

impl Rig {
    /// The app's own code moves the focus to the first field, then the window turns once.
    fn focus_first(&self) {
        self.typist.borrow_mut().focus_first();
        self.window.deliver(WindowEvent::Wake);
    }

    fn focus_second(&self) {
        self.typist.borrow_mut().focus_second();
        self.window.deliver(WindowEvent::Wake);
    }

    /// The key A pressed and its character typed, as Windows sends them; what each answered.
    fn type_a(&self) -> (Option<isize>, Option<isize>) {
        let key = self.window.message(WM_KEYDOWN, VK_A, A_LPARAM);
        let typed = self.window.message(WM_CHAR, usize::from(b'a'), A_LPARAM);
        (key, typed)
    }

    fn first_text(&self) -> String {
        self.typist.borrow_mut().first_text()
    }

    /// The steps taken, but the notices.
    fn calls(&self) -> Vec<Step> {
        let mut steps = self.record.take();
        steps.retain(|step| !matches!(step, Step::Notify(_)));
        steps
    }
}

#[test]
fn a_secret_field_detaches_the_document_manager() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.focus_first();
    assert_eq!(rig.record.take(), [Step::SetFocus(TsfFocus::Secret, true)]);
    rig.type_a();
    assert_eq!(rig.record.take(), [], "no key offered to a text service");
    assert_eq!(
        rig.first_text(),
        "a",
        "typed as on a window with no text services"
    );
}

#[test]
fn leaving_a_secret_field_restores_it() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.focus_first();
    rig.record.take();
    rig.focus_second();
    assert_eq!(
        rig.record.take(),
        [Step::SetFocus(TsfFocus::Field { scope: 0 }, true)]
    );
    rig.type_a();
    assert_eq!(rig.calls(), [Step::Key(true)], "offered again");
}

#[test]
fn a_key_a_text_service_eats_reaches_no_app() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.eat.set(true);
    let (key, typed) = rig.type_a();
    assert_eq!(
        (key, typed),
        (Some(0), Some(0)),
        "both answered, neither passed on"
    );
    assert_eq!(rig.first_text(), "", "its character is dropped");
}

#[test]
fn a_key_no_text_service_eats_reaches_the_app() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.take();
    rig.type_a();
    assert_eq!(rig.calls(), [Step::Key(true)]);
    assert_eq!(rig.first_text(), "a");
}

#[test]
fn typing_tells_the_text_services_the_change() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.take();
    rig.type_a();
    let told = rig.record.take().into_iter().find_map(|step| match step {
        Step::Notify(notices) => Some(notices),
        _ => None,
    });
    let told = told.expect("told after the character");
    assert_eq!(
        told.text,
        Some(WholeTextChange {
            old_len: 0,
            new_len: 1
        })
    );
    assert!(told.selection);
}

#[test]
fn the_framework_is_called_with_the_client_free() {
    let rig = rig(InputKind::Text, "");
    rig.record.call_back.set(true);
    rig.focus_first();
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [
            Step::LeaveField(false),
            Step::SetFocus(TsfFocus::Field { scope: 0 }, true),
            Step::CalledBack(true),
            Step::Key(true),
            Step::CalledBack(true),
        ]
    );
}

#[test]
fn the_old_context_goes_before_the_new_field_is_served() {
    let rig = rig(InputKind::Text, "hello");
    rig.focus_second();
    rig.record.take();
    rig.record.call_back.set(true);
    rig.focus_first();
    assert_eq!(
        rig.calls(),
        [
            Step::LeaveField(false),
            Step::SetFocus(TsfFocus::Field { scope: 0 }, true),
            Step::CalledBack(true),
        ],
        "a call back through the old context finds no field"
    );
}

#[test]
fn a_store_call_from_inside_the_client_is_refused() {
    let rig = rig(InputKind::Text, "");
    rig.record.from_inside.set(Some(true));
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [Step::CalledBack(false)]);
}

#[test]
fn a_key_while_the_client_runs_is_not_offered() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.take();
    rig.record.call_back.set(true);
    rig.record.key_inside.set(true);
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.calls(), [], "the store could not answer");
}

#[test]
fn a_focus_moved_by_a_store_call_offers_no_key() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.focus_second();
    assert_eq!(
        rig.record.take(),
        [Step::SetFocus(TsfFocus::Field { scope: 0 }, true)]
    );
    // A text service's edit makes the app move its focus into the secret field, as an Enter that
    // goes to the next field does: the store's call ends with no turn of the window.
    let (focus, secret) = {
        let typist = rig.typist.borrow();
        (typist.focus, typist.first.id)
    };
    let moved = rig.window.text_store(|core, _| {
        core.app_mut().update(|| focus.set(Some(secret)));
        ((), true)
    });
    assert!(moved.is_some());
    assert_eq!(
        rig.record.take(),
        [],
        "the framework is not called inside the store's call"
    );
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [Step::SetFocus(TsfFocus::Secret, true)],
        "the framework hears of the secret first, and the key is not offered"
    );
    assert_eq!(
        rig.first_text(),
        "a",
        "typed into the secret as a character"
    );
}

#[test]
fn a_field_moved_to_by_a_store_call_is_fresh_before_its_key() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.take();
    let (focus, other) = {
        let typist = rig.typist.borrow();
        (typist.focus, typist.second.id)
    };
    let moved = rig.window.text_store(|core, _| {
        core.app_mut().update(|| focus.set(Some(other)));
        ((), true)
    });
    assert!(moved.is_some());
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [
            Step::SetFocus(TsfFocus::Field { scope: 0 }, true),
            Step::Key(true)
        ],
        "the new field's fresh context comes before the key is offered"
    );
}

#[test]
fn a_key_inside_a_lock_after_a_move_is_not_offered() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.focus_second();
    rig.record.take();
    // A text service holds a lock, so the move cannot be told before the key comes.
    let granted = rig.typist.borrow_mut().store().locks.request(TS_LF_READ);
    assert!(matches!(granted, LockAnswer::Granted(_)));
    let (focus, secret) = {
        let typist = rig.typist.borrow();
        (typist.focus, typist.first.id)
    };
    assert!(
        rig.window
            .text_store(|core, _| {
                core.app_mut().update(|| focus.set(Some(secret)));
                ((), true)
            })
            .is_some()
    );
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [],
        "the app's focus is a secret: no key is offered"
    );
    assert_eq!(rig.typist.borrow_mut().store().locks.release(), None);
}

#[test]
fn a_key_inside_a_lock_types_into_the_new_field() {
    let rig = rig(InputKind::Text, "");
    rig.focus_second();
    rig.record.take();
    rig.record.eat.set(true);
    let granted = rig.typist.borrow_mut().store().locks.request(TS_LF_READ);
    assert!(matches!(granted, LockAnswer::Granted(_)));
    rig.typist.borrow_mut().focus_first();
    rig.type_a();
    assert_eq!(rig.calls(), [], "not offered through the old context");
    assert_eq!(rig.first_text(), "a", "and not lost");
    assert_eq!(rig.typist.borrow_mut().store().locks.release(), None);
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [
            Step::SetFocus(TsfFocus::Field { scope: 0 }, true),
            Step::Key(true)
        ],
        "offered again once the framework knows the field"
    );
}

#[test]
fn a_refused_focus_offers_no_key() {
    let rig = rig(InputKind::Text, "");
    rig.record.refuse_focus.set(true);
    rig.focus_first();
    assert_eq!(
        rig.record.take(),
        [Step::SetFocus(TsfFocus::Field { scope: 0 }, true)]
    );
    rig.type_a();
    assert_eq!(
        rig.calls(),
        [],
        "the framework has no field: no key is offered"
    );
    assert_eq!(rig.first_text(), "a");
}

#[test]
fn the_store_reads_the_field_through_the_window() {
    let rig = rig(InputKind::Text, "hello");
    rig.focus_first();
    // A lock as `RequestLock` grants it, with nothing of the app borrowed.
    let granted = rig.typist.borrow_mut().store().locks.request(TS_LF_READ);
    assert!(matches!(granted, LockAnswer::Granted(_)));
    let read = rig.window.text_store(|core, store| {
        let mut into = [0; 8];
        let read = text(core, store, (0, -1), &mut into).map(|read| read.copied);
        ((read, end(core, store), into), false)
    });
    assert_eq!(rig.typist.borrow_mut().store().locks.release(), None);
    let (copied, len, units) = read.expect("an app");
    assert_eq!((copied, len), (Ok(5), Ok(5)));
    assert_eq!(&units[..5], "hello".encode_utf16().collect::<Vec<_>>());
}

#[test]
fn a_panic_inside_the_store_returns_e_fail() {
    let rig = rig(InputKind::Text, "");
    let answer = rig.window.store_method(|| {
        rig.window
            .text_store(|_, _| -> ((), bool) { panic!("in the app") })
            .map_or(1, |()| 0)
    });
    assert_eq!(answer, E_FAIL);
    assert!(
        rig.lines
            .lock()
            .expect("lines")
            .iter()
            .any(|line| line == "panic=tsf_store"),
        "the entry is named"
    );
    assert_eq!(rig.record.take(), [Step::PostClose]);
    assert_eq!(rig.window.exit_code(), None, "not inside the call");
    assert!(
        rig.window.text_store(|_, _| ((), false)).is_some(),
        "the client is free again"
    );
    assert_eq!(rig.window.message(WM_CLOSE, 0, 0), Some(0));
    assert_eq!(rig.window.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));
    assert_eq!(rig.record.take(), [Step::End, Step::Destroy]);
}

#[test]
fn a_refused_timer_in_the_store_closes_after_the_call() {
    let rig = rig(InputKind::Text, "");
    rig.record.refuse_timer.set(true);
    // A frame is wanted: the timer is cancelled for the tick, and Windows refuses.
    assert!(rig.window.text_store(|_, _| ((), true)).is_some());
    assert_eq!(rig.record.take(), [Step::PostClose]);
    assert_eq!(rig.window.exit_code(), None);
    let _ = rig.window.message(WM_CLOSE, 0, 0);
    assert_eq!(
        rig.window.exit_code(),
        Some(crate::window::LOOP_FAILED_EXIT_CODE)
    );
}

#[test]
fn the_close_lets_the_text_services_go_before_the_window() {
    let rig = rig(InputKind::Text, "");
    rig.focus_first();
    rig.record.take();
    rig.window.close();
    assert_eq!(rig.record.take(), [Step::End, Step::Destroy]);
}

#[test]
fn a_move_tells_the_text_services_the_fields_place() {
    let rig = rig(InputKind::Text, "abc");
    rig.focus_first();
    rig.record.take();
    assert_eq!(
        rig.window.message(WM_MOVE, 0, 0),
        None,
        "Windows' own steps run too"
    );
    assert_eq!(
        rig.record.take(),
        [Step::Notify(Notices {
            text: None,
            selection: false,
            layout: true
        })]
    );
}

#[test]
fn serving_the_text_services_makes_no_heap_operation() {
    let rig = rig(InputKind::Text, "abc");
    rig.focus_first();
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| rig.window.deliver(WindowEvent::Wake));
    assert_eq!(ops, 0, "a turn with a field served and nothing owed");
}
