//! Accessibility in the window's state over a fake adapter: the first `WM_GETOBJECT` for UI
//! Automation's root asks the client for its tree, another object id goes to Windows, the
//! client's work reaches the adapter after it returned, actions reach the client, and the
//! adapter goes before the window.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::super::input::{InputReads, Readings};
use super::super::state::*;
use super::super::*;
use crate::accessibility::{
    AccessibilityPort, AccessibilityWork, UIA_ROOT_OBJECT_ID, WM_ACCESSIBILITY_ACTION, WM_GETOBJECT,
};
use crate::event_loop::TimerSetting;
use crate::messages::ScreenPoint;
use crate::messages::window::WindowRect;
use crate::vsync::VsyncNews;

/// `OBJID_CLIENT`: MSAA's client area, which Windows answers.
const OBJID_CLIENT: isize = -4;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    RootAsked,
    Activated,
    Fresh,
    Update,
    Action,
    End,
    ClientClosed,
    Destroy,
}

#[derive(Default)]
struct Record {
    steps: RefCell<Vec<Step>>,
    /// The adapter is active: it asks for no tree again.
    active: Cell<bool>,
    /// What the client's next take hands over.
    work: Cell<Option<bool>>,
    actions: RefCell<Vec<ActionRequest>>,
    window: RefCell<Weak<WindowState<Calls>>>,
    /// A message Windows sends the window from inside the client's next event, and its answer.
    inside: Cell<Option<(u32, isize)>>,
    inside_answer: Cell<Option<Option<isize>>>,
}

impl Record {
    fn push(&self, step: Step) {
        self.steps.borrow_mut().push(step);
    }

    fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.steps.borrow_mut())
    }
}

fn tree() -> TreeUpdate {
    TreeUpdate {
        nodes: vec![(NodeId(0), Node::new(Role::Window))],
        tree: Some(TreeInfo::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    }
}

/// Asks for the first tree once, as `accesskit_windows` does, and answers 7.
struct Adapter(Rc<Record>);

impl AccessibilityPort for Adapter {
    fn root_object(
        &self,
        _wparam: usize,
        _lparam: isize,
        initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize> {
        self.0.push(Step::RootAsked);
        if !self.0.active.get() {
            self.0.active.set(initial().is_some());
        }
        Some(7)
    }
    fn update(&self, _tree: TreeUpdate) {
        self.0.push(Step::Update);
    }
    fn focus(&self, _focused: bool) {}
    fn fresh(&self) {
        self.0.push(Step::Fresh);
    }
    fn take_actions(&self) -> Vec<ActionRequest> {
        std::mem::take(&mut *self.0.actions.borrow_mut())
    }
    fn put_back(&self, requests: Vec<ActionRequest>) {
        let mut actions = self.0.actions.borrow_mut();
        let later = std::mem::replace(&mut *actions, requests);
        actions.extend(later);
    }
    fn end(&self) {
        self.0.push(Step::End);
    }
}

struct Calls {
    record: Rc<Record>,
    adapter: Adapter,
}

impl WindowCalls for Calls {
    fn now_ns(&self) -> i64 {
        0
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
        self.record.push(Step::Destroy);
    }
    fn set_cursor(&self, _system_cursor: u16) {}
    fn accessibility(&self) -> &dyn AccessibilityPort {
        &self.adapter
    }
}

impl InputReads for Calls {
    fn pointer_readings(&self, _id: u16, _history: bool, _into: &mut Readings) {}
    fn client_origin(&self) -> Option<ScreenPoint> {
        None
    }
    fn mouse_is_pointer(&self) -> bool {
        true
    }
    fn message_position(&self) -> ScreenPoint {
        ScreenPoint::default()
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
    fn event(&mut self, _event: WindowEvent, _now_ns: i64) -> Answer {
        if let Some((msg, lparam)) = self.0.inside.take() {
            let window = self.0.window.borrow().upgrade().expect("the window");
            self.0
                .inside_answer
                .set(Some(window.message(msg, 0, lparam)));
        }
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    fn accessibility_activate(&mut self) -> Option<TreeUpdate> {
        self.0.push(Step::Activated);
        Some(tree())
    }

    fn take_accessibility(&mut self) -> AccessibilityWork {
        match self.0.work.take() {
            Some(fresh) => AccessibilityWork {
                fresh,
                tree: Some(tree()),
            },
            None => AccessibilityWork::default(),
        }
    }

    fn accessibility_action(&mut self, _request: ActionRequest, _now_ns: i64) -> Answer {
        self.0.push(Step::Action);
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    fn close(self: Box<Self>) -> i32 {
        self.0.push(Step::ClientClosed);
        0
    }
}

fn rig() -> (Rc<WindowState<Calls>>, Rc<Record>) {
    let record = Rc::new(Record::default());
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let client = Box::new(Client(Rc::clone(&record)));
    let calls = Calls {
        record: Rc::clone(&record),
        adapter: Adapter(Rc::clone(&record)),
    };
    let window = Rc::new(WindowState::new(client, calls, log, 96));
    record.window.replace(Rc::downgrade(&window));
    (window, record)
}

fn click() -> ActionRequest {
    ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(0),
        data: None,
    }
}

#[test]
fn a_get_object_while_the_client_runs_gets_the_tree_once_it_returned() {
    let (window, record) = rig();
    record
        .inside
        .set(Some((WM_GETOBJECT, UIA_ROOT_OBJECT_ID as isize)));
    window.deliver(WindowEvent::Wake);
    assert_eq!(
        record.inside_answer.take(),
        Some(Some(7)),
        "a placeholder root"
    );
    assert_eq!(
        record.take(),
        [Step::RootAsked, Step::Activated, Step::Update],
        "the tree follows once the client returned"
    );
}

#[test]
fn an_action_while_the_client_runs_waits_for_it() {
    let (window, record) = rig();
    record.actions.borrow_mut().push(click());
    record.inside.set(Some((WM_ACCESSIBILITY_ACTION, 0)));
    window.deliver(WindowEvent::Wake);
    assert_eq!(record.inside_answer.take(), Some(Some(0)));
    assert_eq!(
        record.take(),
        [Step::Action],
        "kept, and told once it returned"
    );
    assert!(record.actions.borrow().is_empty());
}

#[test]
fn the_adapter_is_made_on_the_first_get_object() {
    let (window, record) = rig();
    let root = UIA_ROOT_OBJECT_ID as isize;
    assert_eq!(window.message(WM_GETOBJECT, 0, root), Some(7));
    assert_eq!(record.take(), [Step::RootAsked, Step::Activated]);
    assert_eq!(window.message(WM_GETOBJECT, 0, root), Some(7));
    assert_eq!(record.take(), [Step::RootAsked], "asked once");
}

#[test]
fn a_get_object_for_another_id_is_passed_on() {
    let (window, record) = rig();
    assert_eq!(window.message(WM_GETOBJECT, 0, OBJID_CLIENT), None);
    assert_eq!(
        record.take(),
        [],
        "neither the adapter nor the client is asked"
    );
}

#[test]
fn the_clients_work_reaches_the_adapter_once_it_returned() {
    let (window, record) = rig();
    record.work.set(Some(true));
    window.deliver(WindowEvent::Wake);
    assert_eq!(
        record.take(),
        [Step::Fresh, Step::Update],
        "a fresh adapter first"
    );
}

#[test]
fn a_queued_action_reaches_the_client() {
    let (window, record) = rig();
    record.actions.borrow_mut().push(click());
    assert_eq!(window.message(WM_ACCESSIBILITY_ACTION, 0, 0), Some(0));
    assert_eq!(record.take(), [Step::Action]);
    assert_eq!(window.message(WM_ACCESSIBILITY_ACTION, 0, 0), Some(0));
    assert_eq!(record.take(), [], "a post with nothing queued does nothing");
}

#[test]
fn the_adapter_goes_before_the_window() {
    let (window, record) = rig();
    window.close();
    assert_eq!(
        record.take(),
        [Step::ClientClosed, Step::End, Step::Destroy]
    );
}
