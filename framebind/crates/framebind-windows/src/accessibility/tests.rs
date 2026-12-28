//! The pacing, the trees handed over and the action handler, over a driver of an app with a
//! label and a secret field. No UI Automation runs here: the machine tests on Windows ask it.

use std::sync::{Arc, Mutex};

use accesskit::{Action, ActionHandler, ActionRequest, NodeId, Role, TreeId, TreeUpdate};
use framebind_core::{
    BuildCx, Capitalize, Dimension, EditColors, EnterAction, InputConfig, InputKind, LayoutStyle,
    Offsets, Position, Rgba, Signal, TextInputConfig, signal,
};
use framebind_host::AppConfig;
use framebind_host::driver::testing::{FRAME_NS, Fixture, fixture_with};
use framebind_host::host::{AccessibilitySync, Log};
use framebind_host::testing::{lines, recording_log};
use framebind_text::{EditBuffer, TextStyle};

use super::{ActionQueue, MAX_ACTIONS, QueuedActions, WindowsSync, asks_for_root};
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::test_support::fonts;

pub(super) const SECRET: &str = "hunter2";
const INK: Rgba = Rgba(20, 20, 20, 255);
/// After every settling frame.
const T: i64 = FRAME_NS * 300;
/// The pacing's interval: 100 ms.
const INTERVAL_NS: i64 = 100_000_000;

struct Rig {
    fixture: Fixture<WindowsInput>,
    sync: WindowsSync,
    label: Signal<String>,
    kind: Signal<InputKind>,
    now_ns: i64,
}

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

/// The app: a label, and a field of `kind` over a secret buffer holding [`SECRET`]. The core
/// masks revealed secrets, as the driver of `super::driver` has it.
type Made = (Signal<String>, Signal<InputKind>);

/// The app of [`rig`]: a label, and a field of `kind` over a secret buffer holding [`SECRET`];
/// `made` gets their signals.
pub(super) fn secret_app(
    kind: InputKind,
    made: &std::rc::Rc<std::cell::Cell<Option<Made>>>,
) -> AppConfig {
    let kept = std::rc::Rc::clone(made);
    AppConfig::new(move || {
        let kept = std::rc::Rc::clone(&kept);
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

fn rig(kind: InputKind) -> Rig {
    let made = std::rc::Rc::default();
    let app = secret_app(kind, &made);
    let mut fixture = fixture_with(fonts(), app, FIELD_KEYS, WindowsInput::new());
    fixture.driver.core.app_mut().mask_revealed_secrets(true);
    let (label, kind) = made.get().expect("the root was built");
    Rig {
        fixture,
        sync: WindowsSync::default(),
        label,
        kind,
        now_ns: T,
    }
}

impl Rig {
    fn activate(&mut self) -> TreeUpdate {
        let app = &mut self.fixture.driver.core.app;
        self.sync.activate(app)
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
fn the_first_ask_activates_and_hands_the_whole_tree() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    assert_eq!(
        rig.sync.trees_built(),
        0,
        "nothing built before a client asks"
    );
    rig.relabel("two", FRAME_NS);
    assert!(
        rig.sync.take_work().tree.is_none(),
        "inactive: nothing built"
    );
    let tree = rig.activate();
    assert!(tree.tree.is_some(), "the whole tree");
    assert_eq!(rig.sync.trees_built(), 1);
}

#[test]
fn routine_changes_wait_for_the_interval() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    let _ = rig.activate();
    rig.relabel("two", FRAME_NS);
    assert!(
        rig.sync.take_work().tree.is_some(),
        "the first change goes at once"
    );
    rig.relabel("three", FRAME_NS);
    assert!(rig.sync.take_work().tree.is_none(), "the next waits");
    let deadline = rig.sync.deadline_ns(rig.fixture.driver.core.app());
    assert_eq!(deadline, Some(rig.now_ns - FRAME_NS + INTERVAL_NS));
    rig.frame(INTERVAL_NS);
    assert!(
        rig.sync.take_work().tree.is_some(),
        "and goes at the interval"
    );
}

#[test]
fn a_masked_secret_is_bullets_in_the_tree() {
    let mut rig = rig(InputKind::Secret { revealed: false });
    assert_masked(&rig.activate());
}

#[test]
fn a_revealed_secret_is_bullets_in_the_tree_too() {
    let mut rig = rig(InputKind::Secret { revealed: true });
    assert_masked(&rig.activate());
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
    let tree = rig
        .sync
        .take_work()
        .tree
        .expect("the reveal is handed over");
    assert_masked(&tree);
}

#[test]
fn background_hands_the_masked_tree_over() {
    let mut rig = rig(InputKind::Secret { revealed: true });
    let _ = rig.activate();
    rig.fixture.driver.core.foreground(false, &mut rig.sync);
    let work = rig.sync.take_work();
    assert!(work.fresh, "the adapter goes for a fresh one");
    assert!(
        work.tree.is_none(),
        "the old adapter is handed nothing more"
    );
    rig.relabel("two", INTERVAL_NS);
    assert!(
        rig.sync.take_work().tree.is_none(),
        "the fresh one is inactive"
    );
    assert_masked(&rig.activate());
}

#[test]
fn only_the_root_object_id_asks_for_the_root() {
    // -25 sign-extended, and zero-extended as a 32-bit sender gives it.
    assert!(asks_for_root(-25));
    assert!(asks_for_root(0xFFFF_FFE7));
    // OBJID_CLIENT, OBJID_WINDOW and a child id.
    assert!(!asks_for_root(-4));
    assert!(!asks_for_root(0));
    assert!(!asks_for_root(5));
}

fn request() -> ActionRequest {
    ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(1),
        data: None,
    }
}

fn handler(nudge: Arc<dyn Fn() + Send + Sync>) -> (QueuedActions, Arc<Mutex<Vec<String>>>) {
    let (logged, log) = recording_log();
    let errors: Log = Arc::new(log);
    let actions = QueuedActions {
        queue: ActionQueue::default(),
        nudge,
        errors,
    };
    (actions, logged)
}

#[test]
fn an_action_is_queued_and_nudges_the_window() {
    let nudged = Arc::new(Mutex::new(0));
    let count = Arc::clone(&nudged);
    let (mut actions, _) = handler(Arc::new(move || *count.lock().expect("lock") += 1));
    actions.do_action(request());
    assert_eq!(actions.queue.take().len(), 1);
    assert_eq!(*nudged.lock().expect("lock"), 1);
}

#[test]
fn actions_past_the_bound_are_dropped() {
    let (mut actions, _) = handler(Arc::new(|| {}));
    for _ in 0..MAX_ACTIONS + 3 {
        actions.do_action(request());
    }
    assert_eq!(actions.queue.take().len(), MAX_ACTIONS);
}

/// Actions the window could not run yet go before those that came since, in their order, and the
/// bound holds: past it the newest go.
#[test]
fn actions_put_back_go_first() {
    let of = |id| ActionRequest {
        target_node: NodeId(id),
        ..request()
    };
    let ids = |queue: &ActionQueue| -> Vec<u64> {
        let all = queue.take();
        all.iter().map(|request| request.target_node.0).collect()
    };
    let queue = ActionQueue::default();
    assert!(queue.push(of(3)));
    queue.put_back(vec![of(1), of(2)]);
    assert_eq!(ids(&queue), [1, 2, 3]);

    for id in 0..MAX_ACTIONS as u64 {
        assert!(queue.push(of(id)));
    }
    queue.put_back(vec![of(900), of(901)]);
    let kept = ids(&queue);
    assert_eq!(kept.len(), MAX_ACTIONS);
    assert_eq!(kept[..3], [900, 901, 0]);
}

/// The plan's `a_panic_in_the_provider_returns_e_fail`: the providers are `accesskit_windows`'s,
/// and the only code of ours they run is this handler, whose panic stays inside the guard.
#[test]
fn a_panic_in_the_action_handler_stays_in_the_guard() {
    let (mut actions, logged) = handler(Arc::new(|| panic!("nudge")));
    actions.do_action(request());
    assert_eq!(lines(&logged), ["panic=uia_action"]);
}
