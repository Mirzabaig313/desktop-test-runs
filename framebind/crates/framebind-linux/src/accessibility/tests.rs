//! The pacing, the trees handed over, the adapter made and dropped as the screen reader comes and
//! goes, and the handlers, over a driver of an app with a label and a secret field and a fake
//! adapter. No AT-SPI runs here: the machine test on Linux asks it (`machine_tests`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler,
    NodeId, Role, TreeId, TreeUpdate,
};
use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, EnterAction, InputConfig, InputKind, LayoutStyle,
    Offsets, Position, Rgba, Signal, TextInputConfig, signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::testing::FRAME_NS;
use framebind_host::host::{AccessibilitySync, Log};
use framebind_host::testing::{lines, recording_log};
use framebind_text::{EditBuffer, TextStyle};

use super::{AdapterHandle, Handlers, LinuxAccessibility, LinuxSync, MAX_ACTIONS, Signals};
use crate::test_support::{Fixture, fixture_of};

pub(super) const SECRET: &str = "hunter2";
const INK: Rgba = Rgba(20, 20, 20, 255);
/// After every settling frame.
const T: i64 = FRAME_NS * 300;
/// The pacing's interval: 100 ms.
const INTERVAL_NS: i64 = 100_000_000;

fn at(cx: &mut BuildCx, id: framebind_core::ElementId, top_dp: f32) {
    cx.bind_layout(id, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(top_dp),
            ..Offsets::default()
        },
        width: Dimension::Dp(400.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
}

pub(super) type Made = (Signal<String>, Signal<InputKind>);

/// A label, and a field of `kind` over a secret buffer holding [`SECRET`]; `made` gets their
/// signals.
pub(super) fn secret_app(kind: InputKind, made: &Rc<Cell<Option<Made>>>) -> AppConfig {
    let kept = Rc::clone(made);
    AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let label = signal(String::from("one"));
            let kind = signal(kind);
            let text = cx.text(move || label.get(), || (TextStyle::new(16.0), INK));
            at(cx, text, 0.0);
            let mut secret = EditBuffer::new_secret();
            secret.insert(SECRET);
            let buffer = signal(secret);
            let field = cx.text(String::new, || (TextStyle::new(16.0), INK));
            at(cx, field, 60.0);
            let editable = cx.editable(
                field,
                buffer,
                || false,
                || true,
                || EditColors::new(INK, INK, INK),
            );
            let config =
                move || InputConfig::new(kind.get(), EnterAction::Done, true, Capitalize::None);
            cx.text_input(field, TextInputConfig::new(editable, buffer, config));
            cx.set_children(root, &[text, field]);
            kept.set(Some((label, kind)));
            root
        }
    })
}

/// What the fake adapters were told, all of them in order.
#[derive(Debug, PartialEq)]
enum Told {
    Made(usize),
    Tree(usize),
    Focus(usize, bool),
    Dropped(usize),
}

type Record = Rc<RefCell<Vec<Told>>>;

struct FakeAdapter {
    id: usize,
    record: Record,
    trees: Rc<RefCell<Vec<TreeUpdate>>>,
}

impl AdapterHandle for FakeAdapter {
    fn update_if_active(&mut self, tree: TreeUpdate) {
        self.record.borrow_mut().push(Told::Tree(self.id));
        self.trees.borrow_mut().push(tree);
    }

    fn focus(&mut self, focused: bool) {
        self.record.borrow_mut().push(Told::Focus(self.id, focused));
    }
}

impl Drop for FakeAdapter {
    fn drop(&mut self) {
        self.record.borrow_mut().push(Told::Dropped(self.id));
    }
}

struct Rig {
    fixture: Fixture,
    sync: LinuxSync,
    port: LinuxAccessibility<FakeAdapter>,
    /// The signals of each adapter made, in order.
    signals: Rc<RefCell<Vec<Arc<Signals>>>>,
    record: Record,
    trees: Rc<RefCell<Vec<TreeUpdate>>>,
    wakes: Arc<AtomicUsize>,
    label: Signal<String>,
    kind: Signal<InputKind>,
    now_ns: i64,
}

fn rig(kind: InputKind) -> Rig {
    rig_masking(kind, true)
}

/// [`rig`], with the core masking revealed secrets in the tree or not.
fn rig_masking(kind: InputKind, masks: bool) -> Rig {
    let made = Rc::default();
    let mut fixture = fixture_of(secret_app(kind, &made));
    fixture.driver.core.app_mut().mask_revealed_secrets(masks);
    let (label, kind) = made.get().expect("the root was built");
    let record: Record = Rc::default();
    let trees = Rc::default();
    let signals: Rc<RefCell<Vec<Arc<Signals>>>> = Rc::default();
    let (kept_record, kept_trees, kept_signals) =
        (Rc::clone(&record), Rc::clone(&trees), Rc::clone(&signals));
    let make = Box::new(move |given: &Arc<Signals>| {
        let id = kept_signals.borrow().len();
        kept_signals.borrow_mut().push(Arc::clone(given));
        kept_record.borrow_mut().push(Told::Made(id));
        FakeAdapter {
            id,
            record: Rc::clone(&kept_record),
            trees: Rc::clone(&kept_trees),
        }
    });
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&wakes);
    let wake = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let (_, log) = recording_log();
    Rig {
        fixture,
        sync: LinuxSync::default(),
        port: LinuxAccessibility::new(make, wake, Arc::new(log)),
        signals,
        record,
        trees,
        wakes,
        label,
        kind,
        now_ns: T,
    }
}

impl Rig {
    fn screen_reader(&mut self, on: bool) {
        self.port.screen_reader(on);
    }

    /// The newest adapter's thread activates it, and the window takes the signals.
    fn activated(&mut self) -> Vec<ActionRequest> {
        let signals = Arc::clone(self.signals.borrow().last().expect("an adapter"));
        assert!(Handlers(signals).request_initial_tree().is_none());
        self.take_signals()
    }

    fn take_signals(&mut self) -> Vec<ActionRequest> {
        let app = &mut self.fixture.driver.core.app;
        self.port.take_signals(&mut self.sync, app)
    }

    /// The window's turn after a call into the driver.
    fn carry_out(&mut self) {
        let work = self.sync.take_work();
        self.port.carry_out(work);
    }

    /// The label's text becomes `text` (a routine change), and a frame `after_ns` later.
    fn relabel(&mut self, text: &str, after_ns: i64) {
        let (label, text) = (self.label, text.to_owned());
        self.fixture
            .driver
            .core
            .app_mut()
            .update(move || label.set(text));
        self.frame(after_ns);
    }

    fn frame(&mut self, after_ns: i64) {
        self.now_ns += after_ns;
        let _ = self.fixture.driver.core.frame(self.now_ns, &mut self.sync);
        self.carry_out();
    }

    fn trees_told(&self) -> usize {
        self.record
            .borrow()
            .iter()
            .filter(|told| matches!(told, Told::Tree(_)))
            .count()
    }

    fn last_tree(&self) -> TreeUpdate {
        self.trees.borrow().last().expect("a tree").clone()
    }
}

/// The text inputs' roles, and the values of every node, in `tree`.
fn fields_of(tree: &TreeUpdate) -> (Vec<Role>, Vec<String>) {
    let roles = tree
        .nodes
        .iter()
        .map(|(_, n)| n.role())
        .filter(|r| matches!(r, Role::PasswordInput | Role::TextInput))
        .collect();
    let values = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect();
    (roles, values)
}

/// The field is a password of bullets, one per character, and no node holds the secret.
fn assert_masked(tree: &TreeUpdate) {
    let (roles, values) = fields_of(tree);
    assert_eq!(roles, [Role::PasswordInput], "marked a password");
    assert!(
        values.iter().any(|v| v == &"•".repeat(SECRET.len())),
        "its value is the mask: {values:?}"
    );
    assert!(
        values.iter().all(|v| !v.contains(SECRET)),
        "no value or text run holds the secret"
    );
}

#[test]
fn no_adapter_while_no_screen_reader_is_on() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(false);
    rig.relabel("two", FRAME_NS);
    assert!(!rig.port.has_adapter());
    assert!(rig.record.borrow().is_empty(), "nothing made");
    assert_eq!(rig.sync.trees_built(), 0, "no tree built");
    assert_eq!(rig.wakes.load(Ordering::SeqCst), 0, "nothing woken");
}

#[test]
fn the_first_tree_reaches_the_adapter() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    assert!(rig.port.has_adapter(), "made once a screen reader is on");
    rig.relabel("two", FRAME_NS);
    assert_eq!(rig.trees_told(), 0, "nothing before the activation");
    assert!(rig.activated().is_empty());
    assert_eq!(
        rig.wakes.load(Ordering::SeqCst),
        1,
        "the activation woke the window"
    );
    assert_eq!(rig.trees_told(), 1);
    let tree = rig.last_tree();
    assert!(tree.tree.is_some(), "the whole tree");
    let toolkit = tree.tree.and_then(|tree| tree.toolkit_name);
    assert_eq!(
        toolkit.as_deref(),
        Some("framebind-core"),
        "the toolkit's name"
    );
}

#[test]
fn routine_changes_wait_for_the_interval() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    rig.relabel("two", FRAME_NS);
    assert_eq!(rig.trees_told(), 2, "the first change goes at once");
    rig.relabel("three", FRAME_NS);
    assert_eq!(rig.trees_told(), 2, "the next waits");
    let deadline = rig.sync.deadline_ns(rig.fixture.driver.core.app());
    assert_eq!(deadline, Some(rig.now_ns - FRAME_NS + INTERVAL_NS));
    rig.frame(INTERVAL_NS);
    assert_eq!(rig.trees_told(), 3, "and goes at the interval");
}

#[test]
fn urgent_changes_go_at_once() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    rig.relabel("two", FRAME_NS);
    assert_eq!(rig.trees_told(), 2);
    // A reveal reaches a screen reader as it happens: within the interval, at the next frame.
    let kind = rig.kind;
    rig.fixture
        .driver
        .core
        .app_mut()
        .update(move || kind.set(InputKind::Secret { revealed: true }));
    rig.frame(FRAME_NS);
    assert_eq!(rig.trees_told(), 3, "within the interval, at once");
    assert_masked(&rig.last_tree());
}

#[test]
fn a_masked_secret_is_bullets_in_the_tree() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    assert_masked(&rig.last_tree());
}

#[test]
fn a_revealed_secret_is_bullets_in_the_tree_too() {
    let mut rig = rig(InputKind::Secret { revealed: true });
    rig.screen_reader(true);
    let _ = rig.activated();
    assert_masked(&rig.last_tree());
    let kind = rig.kind;
    rig.fixture
        .driver
        .core
        .app_mut()
        .update(move || kind.set(InputKind::Secret { revealed: false }));
    rig.frame(INTERVAL_NS);
    rig.fixture
        .driver
        .core
        .app_mut()
        .update(move || kind.set(InputKind::Secret { revealed: true }));
    rig.frame(INTERVAL_NS);
    assert_masked(&rig.last_tree());
}

#[test]
fn background_hands_the_masked_tree_over() {
    // The tree is masked by the core's mask of revealed secrets, on in both places: the move
    // to the background masks the frame, not the tree (a run without the core's mask found the
    // fresh adapter's tree holding the revealed text).
    let mut rig = rig(InputKind::Secret { revealed: true });
    rig.screen_reader(true);
    let _ = rig.activated();
    assert_masked(&rig.last_tree());
    rig.fixture.driver.core.foreground(false, &mut rig.sync);
    rig.carry_out();
    assert_eq!(
        rig.record.borrow()[..],
        [
            Told::Made(0),
            Told::Focus(0, false),
            Told::Tree(0),
            Told::Dropped(0),
            Told::Made(1),
            Told::Focus(1, false),
        ],
        "the old adapter goes, with nothing more, before the fresh one"
    );
    rig.relabel("two", INTERVAL_NS);
    assert_eq!(rig.trees_told(), 1, "the fresh one is not yet activated");
    let _ = rig.activated();
    assert_eq!(rig.record.borrow().last(), Some(&Told::Tree(1)));
    assert_masked(&rig.last_tree());
}

#[test]
fn deactivation_stops_the_tree_and_keeps_the_adapter() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    rig.screen_reader(false);
    assert!(rig.port.has_adapter(), "kept: the crate governs it");
    let signals = Arc::clone(&rig.signals.borrow()[0]);
    Handlers(Arc::clone(&signals)).deactivate_accessibility();
    let _ = rig.take_signals();
    let built = rig.sync.trees_built();
    rig.relabel("two", INTERVAL_NS);
    assert_eq!(rig.sync.trees_built(), built, "nothing built after");
    // The crate activates it again when a screen reader comes back.
    assert!(Handlers(signals).request_initial_tree().is_none());
    let _ = rig.take_signals();
    assert_eq!(rig.record.borrow().last(), Some(&Told::Tree(0)));
}

#[test]
fn a_flapping_switch_makes_one_adapter() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    for on in [true, false, true, false, true] {
        rig.screen_reader(on);
    }
    let made = rig
        .record
        .borrow()
        .iter()
        .filter(|told| matches!(told, Told::Made(_)))
        .count();
    assert_eq!(made, 1);
}

#[test]
fn the_focus_reaches_the_adapter_and_a_new_one() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.port.focus(true);
    rig.screen_reader(true);
    rig.port.focus(false);
    assert_eq!(
        rig.record.borrow()[..],
        [Told::Made(0), Told::Focus(0, true), Told::Focus(0, false)]
    );
}

#[test]
fn the_end_drops_the_adapter() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    rig.port.end();
    assert_eq!(rig.record.borrow().last(), Some(&Told::Dropped(0)));
}

fn request() -> ActionRequest {
    ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(1),
        data: None,
    }
}

#[test]
fn an_action_is_queued_and_wakes_the_window() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    let signals = Arc::clone(&rig.signals.borrow()[0]);
    Handlers(signals).do_action(request());
    assert_eq!(rig.wakes.load(Ordering::SeqCst), 2);
    assert_eq!(rig.take_signals(), [request()]);
}

#[test]
fn a_string_action_is_dropped_before_it_is_held() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    rig.screen_reader(true);
    let _ = rig.activated();
    let field = rig
        .last_tree()
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::PasswordInput)
        .map(|(id, _)| *id)
        .expect("the secret field is in the tree");
    let signals = Arc::clone(&rig.signals.borrow()[0]);
    let wakes = rig.wakes.load(Ordering::SeqCst);
    Handlers(signals).do_action(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: field,
        data: Some(ActionData::Value("typed by a peer".into())),
    });
    assert_eq!(rig.wakes.load(Ordering::SeqCst), wakes, "nothing woken");
    assert!(rig.take_signals().is_empty(), "nothing held");
}

fn signals_with(wake: Arc<dyn Fn() + Send + Sync>) -> (Arc<Signals>, Arc<Mutex<Vec<String>>>) {
    let (logged, log) = recording_log();
    let errors: Log = Arc::new(log);
    (Signals::new(wake, errors), logged)
}

#[test]
fn actions_past_the_bound_are_dropped() {
    let (signals, _) = signals_with(Arc::new(|| {}));
    let mut handlers = Handlers(Arc::clone(&signals));
    for _ in 0..MAX_ACTIONS + 3 {
        handlers.do_action(request());
    }
    assert_eq!(signals.take_actions().len(), MAX_ACTIONS);
}

#[test]
fn a_panic_in_a_handler_stays_in_the_guard() {
    let (signals, logged) = signals_with(Arc::new(|| panic!("wake")));
    let mut handlers = Handlers(signals);
    handlers.do_action(request());
    assert!(handlers.request_initial_tree().is_none());
    assert_eq!(
        lines(&logged),
        ["panic=atspi_action", "panic=atspi_activation"]
    );
}
