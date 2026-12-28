//! The text services through the window's state, over fake calls of Windows.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate};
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
use crate::accessibility::{AccessibilityPort, WM_ACCESSIBILITY_ACTION, WM_SETFOCUS};
use crate::event_loop::TimerSetting;
use crate::input::keyboard::KeyboardEvents;
use crate::messages::ScreenPoint;
use crate::messages::character::WM_CHAR;
use crate::messages::key::WM_KEYDOWN;
use crate::messages::window::{WM_KILLFOCUS, WindowRect};
use crate::tsf_map::lock::Notices;
use crate::tsf_map::lock::{LockAnswer, WholeTextChange};
use crate::vsync::VsyncNews;
use crate::window::input::{InputAnswer, InputMessage, InputReads, Readings};
use crate::window::state::{WindowCalls, WindowState};
use crate::window::{Answer, ShowAs, WM_CLOSE, WindowAsk, WindowClient, WindowEvent};

const WM_MOVE: u32 = 0x0003;
const VK_A: usize = 0x41;
/// The scan code of A, and a repeat count of 1.
const A_LPARAM: isize = 1 | 0x1E << 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Whether the store served a field when it was called back meanwhile.
    LeaveField(bool),
    SetFocus(TsfFocus, bool),
    /// The window's input method: given back (`true`) or taken away.
    Method(bool),
    EndCompositions,
    Notify(Notices),
    Key(bool),
    /// Whether the store answered a call made back into it.
    CalledBack(bool),
    End,
    PostClose,
    Destroy,
}

#[derive(Default)]
pub(super) struct Record {
    steps: RefCell<Vec<Step>>,
    window: RefCell<Weak<WindowState<Calls>>>,
    /// A text service takes the keys it is offered.
    eat: Cell<bool>,
    /// The framework calls the store back from each call.
    call_back: Cell<bool>,
    /// The client calls the store from inside its next event.
    from_inside: Cell<Option<bool>>,
    /// A key message comes from inside the client's next event.
    key_inside: Cell<bool>,
    refuse_timer: Cell<bool>,
    /// The framework refuses to move the focus.
    refuse_focus: Cell<bool>,
    /// Windows refuses to give or take the input method.
    refuse_method: Cell<bool>,
    /// This message comes from inside the client's next event.
    message_inside: Cell<Option<u32>>,
    /// A screen reader's queued action, which focuses the first field.
    action: Cell<Option<ActionRequest>>,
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

    /// Reads from the store, as a text service does.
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
    fn accessibility(&self) -> &dyn AccessibilityPort {
        self
    }
    fn attach_input_method(&self, attach: bool) -> bool {
        self.0.push(Step::Method(attach));
        !self.0.refuse_method.get()
    }
    fn post_close(&self) {
        self.0.push(Step::PostClose);
    }
}

impl AccessibilityPort for Calls {
    fn root_object(
        &self,
        _wparam: usize,
        _lparam: isize,
        _initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize> {
        None
    }
    fn update(&self, _tree: TreeUpdate) {}
    fn focus(&self, _focused: bool) {}
    fn fresh(&self) {}
    fn take_actions(&self) -> Vec<ActionRequest> {
        self.0.action.take().into_iter().collect()
    }
    fn put_back(&self, _requests: Vec<ActionRequest>) {}
    fn end(&self) {}
}

impl TextServicesPort for Calls {
    /// Recorded only while the framework calls back.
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

/// The tests here send key messages only.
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

/// The test app's driver as the window's client.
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
        if let Some(msg) = self.record.message_inside.take() {
            assert_eq!(self.record.window().message(msg, 0, 0), None);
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

    fn accessibility_action(&mut self, _request: ActionRequest, _now_ns: i64) -> Answer {
        self.typist.borrow_mut().focus_first();
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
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

/// The first field is of `kind`.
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
    /// The app focuses the first field, and the window runs one turn.
    fn focus_first(&self) {
        self.typist.borrow_mut().focus_first();
        self.window.deliver(WindowEvent::Wake);
    }

    fn focus_second(&self) {
        self.typist.borrow_mut().focus_second();
        self.window.deliver(WindowEvent::Wake);
    }

    /// The window gets the keyboard's focus, or loses it.
    fn keyboard(&self, comes: bool) {
        let msg = if comes { WM_SETFOCUS } else { WM_KILLFOCUS };
        let answer = self.window.message(msg, 0, 0);
        assert_eq!(answer, None, "Windows' own steps run too");
    }

    /// Sends the key A and its character, and returns both answers.
    fn type_a(&self) -> (Option<isize>, Option<isize>) {
        let key = self.window.message(WM_KEYDOWN, VK_A, A_LPARAM);
        let typed = self.window.message(WM_CHAR, usize::from(b'a'), A_LPARAM);
        (key, typed)
    }

    fn first_text(&self) -> String {
        self.typist.borrow_mut().first_text()
    }

    /// The steps so far without the notices.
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

const SECRET_FOCUS: Step = Step::SetFocus(TsfFocus::Secret, true);
const PLAIN_FOCUS: Step = Step::SetFocus(TsfFocus::Field { scope: 0 }, true);

/// A window with the keyboard, whose app has the focus in a secret field.
fn in_a_secret(revealed: bool) -> Rig {
    let rig = rig(InputKind::Secret { revealed }, "");
    rig.keyboard(true);
    assert_eq!(rig.record.take(), [], "no field yet");
    rig.focus_first();
    assert_eq!(rig.record.take(), [Step::Method(false), SECRET_FOCUS]);
    rig
}

#[test]
fn a_secret_field_has_no_input_method() {
    for revealed in [false, true] {
        let rig = in_a_secret(revealed);
        rig.type_a();
        assert_eq!(rig.calls(), [], "taken once, and no key offered");
        assert_eq!(rig.first_text(), "a", "typed by the keyboard's layout");
        rig.focus_second();
        assert_eq!(rig.record.take(), [Step::Method(true), PLAIN_FOCUS]);
    }
}

/// A password tool focuses the field through UI Automation and sends its keys at once.
#[test]
fn a_secret_focused_by_a_screen_reader_loses_the_method_before_a_key() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.keyboard(true);
    rig.record.action.set(Some(ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: NodeId(0),
        data: None,
    }));
    let answer = rig.window.message(WM_ACCESSIBILITY_ACTION, 0, 0);
    assert_eq!(answer, Some(0));
    assert_eq!(rig.record.take(), [Step::Method(false), SECRET_FOCUS]);
}

#[test]
fn a_field_that_turns_secret_loses_the_method() {
    let rig = rig(InputKind::Text, "");
    rig.keyboard(true);
    rig.focus_first();
    assert_eq!(rig.record.take(), [PLAIN_FOCUS]);
    let secret = config(InputKind::Secret { revealed: false });
    rig.typist.borrow_mut().set_first_config(secret);
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [Step::Method(false), SECRET_FOCUS]);
}

/// As when the focused field is removed.
#[test]
fn without_a_field_the_method_is_back() {
    let rig = in_a_secret(false);
    rig.typist.borrow_mut().blur();
    rig.window.deliver(WindowEvent::Wake);
    let nothing = Step::SetFocus(TsfFocus::Nothing, true);
    assert_eq!(rig.record.take(), [Step::Method(true), nothing]);
}

#[test]
fn the_method_follows_the_keyboards_focus() {
    let rig = in_a_secret(false);
    rig.keyboard(false);
    assert_eq!(rig.record.take(), [Step::Method(true)]);
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [], "not while another window has it");
    rig.keyboard(true);
    assert_eq!(rig.record.take(), [Step::Method(false)], "before a key");
}

#[test]
fn the_method_is_back_while_the_client_runs() {
    let rig = in_a_secret(false);
    rig.record.message_inside.set(Some(WM_KILLFOCUS));
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [Step::Method(true)]);
    rig.record.message_inside.set(Some(WM_SETFOCUS));
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [Step::Method(false)], "once it returned");
}

#[test]
fn a_refused_step_is_tried_again() {
    let rig = in_a_secret(false);
    rig.record.refuse_method.set(true);
    rig.focus_second();
    assert_eq!(rig.record.take(), [Step::Method(true), PLAIN_FOCUS]);
    rig.record.refuse_method.set(false);
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [Step::Method(true)]);
    rig.window.deliver(WindowEvent::Wake);
    assert_eq!(rig.record.take(), [], "given back once");
}

#[test]
fn the_method_goes_without_the_text_services() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.record.refuse_focus.set(true);
    rig.keyboard(true);
    rig.focus_first();
    assert_eq!(rig.record.take(), [Step::Method(false), SECRET_FOCUS]);
    rig.focus_second();
    assert_eq!(rig.record.take(), [Step::Method(true), PLAIN_FOCUS]);
}

#[test]
fn the_close_gives_the_method_back() {
    let rig = in_a_secret(false);
    rig.window.close();
    let steps = [Step::Method(true), Step::End, Step::Destroy];
    assert_eq!(rig.record.take(), steps);
    rig.keyboard(false);
    assert_eq!(rig.record.take(), [], "nothing left to do");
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
    // A text service's edit makes the app move its focus, as an Enter that goes to the next field
    // does. The store's call ends without a turn of the window.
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
    // While the lock is held, the text services cannot be told of the new field.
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
    // Granted as `RequestLock` does it, with no borrow of the app.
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
    // A frame is wanted, so the timer is cancelled, and Windows refuses that.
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
