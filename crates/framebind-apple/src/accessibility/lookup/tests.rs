//! An element's way to its node through `Weak<Shared>`, and the decisions made there: what holds
//! it, an action, a custom action, a panic. The elements are the tests' stand-ins, so this runs on
//! the Mac host and on the Catalyst target.

use std::ptr::NonNull;
use std::rc::Rc;

use accesskit::{Action, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};
use accesskit_consumer::{Tree, common_filter};
use framebind_host::host::AccessibilitySync;
use framebind_host::testing::heap;

use super::Lookup;
use crate::accessibility::mapping::{ElementRule, NestedControls, label};
use crate::accessibility::{AppleAccessibility, Shared, Target};
use crate::test_support::{
    FakeElement, FakePort, gallery_app, labelled, record, take_lines, test_hook, with_process_sink,
};

/// The gallery's scale: points to pixels.
const SCALE: f32 = 2.0;

/// The gallery on Home with the glue attached to a stand-in view and asked once, so its tree is
/// built, and the id of the "Add one" button.
fn asked() -> (framebind_core::App, AppleAccessibility<FakePort>, NodeId) {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    let hook = test_hook(accessibility.shared());
    assert!(accessibility.attach(std::ptr::NonNull::dangling(), hook));
    assert!(!accessibility.elements(&mut app, SCALE).is_null());
    let add = accessibility
        .shared()
        .read_tree(|tree| labelled(tree, "Add one"))
        .expect("the tree is free");
    (app, accessibility, add)
}

/// Ids of the hand-built tree of [`hand_built`].
const GROUP: NodeId = NodeId(1);
const INNER: NodeId = NodeId(2);
const TOP: NodeId = NodeId(4);
const FIELD: NodeId = NodeId(5);
const SHOW: NodeId = NodeId(6);
const TEXT: NodeId = NodeId(7);
const GONE: NodeId = NodeId(99);

fn button(label: &str, y: f64) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(label);
    node.add_action(Action::Click);
    node.set_bounds(Rect::new(0.0, y, 100.0, y + 20.0));
    node
}

/// Shared state attached to a stand-in view, holding a window with a group of two buttons
/// (a container), a top-level button, a field with a "Show" button inside (its extra action)
/// and a label.
fn hand_built() -> Rc<Shared<FakeElement>> {
    let mut window = Node::new(Role::Window);
    window.set_bounds(Rect::new(0.0, 0.0, 200.0, 400.0));
    window.set_children(vec![GROUP, TOP, FIELD, TEXT]);
    let mut group = Node::new(Role::Group);
    group.set_bounds(Rect::new(0.0, 0.0, 200.0, 60.0));
    group.set_children(vec![INNER, NodeId(3)]);
    let mut field = Node::new(Role::TextInput);
    field.set_label("Field");
    field.set_value("x");
    field.set_bounds(Rect::new(0.0, 100.0, 200.0, 140.0));
    field.set_children(vec![SHOW]);
    let mut text = Node::new(Role::Label);
    text.set_value("Text");
    text.set_bounds(Rect::new(0.0, 150.0, 200.0, 170.0));
    let update = TreeUpdate {
        nodes: vec![
            (NodeId(0), window),
            (GROUP, group),
            (INNER, button("Inner", 0.0)),
            (NodeId(3), button("Inner two", 30.0)),
            (TOP, button("Top", 70.0)),
            (FIELD, field),
            (SHOW, button("Show", 110.0)),
            (TEXT, text),
        ],
        tree: Some(TreeInfo::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    };
    let shared = Rc::new(Shared::default());
    assert!(shared.attach(NonNull::dangling(), test_hook(&shared)));
    *shared.tree_mut().expect("the tree is free") = Some(Tree::new(update, true));
    shared
}

fn lookup(shared: &Rc<Shared<FakeElement>>, node: NodeId) -> Lookup<FakeElement> {
    Lookup::new(Rc::downgrade(shared), node)
}

#[test]
fn a_retained_element_answers_nothing_after_forget() {
    let (mut app, mut accessibility, add) = asked();
    let lookup = Lookup::new(Rc::downgrade(accessibility.shared()), add);
    let read = |lookup: &Lookup<_>| {
        let shared = lookup.shared()?;
        lookup.read(&shared, label).flatten()
    };
    assert_eq!(read(&lookup).as_deref(), Some("Add one"), "a live node");

    // The move to the background: the tree goes, the element VoiceOver keeps stays.
    accessibility.forget_tree();
    assert_eq!(read(&lookup), None, "no tree, no answer");

    // The next question builds the tree again, and the node is the same node.
    assert!(!accessibility.elements(&mut app, SCALE).is_null());
    assert_eq!(read(&lookup).as_deref(), Some("Add one"));

    // The host's destroy drops the glue: the element answers nothing and keeps no state alive.
    let state = Rc::downgrade(accessibility.shared());
    drop(accessibility);
    assert!(lookup.shared().is_none(), "the element holds no Shared");
    assert!(state.upgrade().is_none(), "the shared state is freed");
    assert_eq!(read(&lookup), None);
}

#[test]
fn a_gone_node_answers_nothing() {
    let (_app, accessibility, _) = asked();
    let lookup = Lookup::new(Rc::downgrade(accessibility.shared()), NodeId(u64::MAX));
    let shared = lookup.shared().expect("the glue lives");
    assert_eq!(lookup.read(&shared, |_| ()), None, "a stale id");
}

#[test]
fn a_borrowed_tree_answers_nothing() {
    let (_app, accessibility, add) = asked();
    let lookup = Lookup::new(Rc::downgrade(accessibility.shared()), add);
    let shared = lookup.shared().expect("the glue lives");
    let held = shared.hold_tree();
    assert_eq!(lookup.read(&shared, |_| ()), None, "no panic, no answer");
    drop(held);
    assert_eq!(lookup.read(&shared, |_| ()), Some(()));
}

#[test]
fn a_lookup_read_allocates_nothing() {
    let (_app, accessibility, add) = asked();
    let lookup = Lookup::new(Rc::downgrade(accessibility.shared()), add);
    let mut rule = None;
    let ops = heap::ops_here(|| {
        if let Some(shared) = lookup.shared() {
            rule = lookup.read(&shared, ElementRule::of);
        }
    });
    assert_eq!(rule, Some(ElementRule::Leaf));
    assert_eq!(ops, 0, "a lookup and a leaf's rule");
}

#[test]
fn a_released_lookup_answers_nothing() {
    let (_app, accessibility, add) = asked();
    let lookup = Lookup::new(Rc::downgrade(accessibility.shared()), add);
    assert!(lookup.shared().is_some());
    let weak_before = Rc::weak_count(accessibility.shared());
    lookup.release();
    lookup.release();
    assert!(
        lookup.shared().is_none(),
        "a released lookup reaches nothing"
    );
    assert_eq!(
        Rc::weak_count(accessibility.shared()),
        weak_before - 1,
        "the weak reference is dropped once"
    );
}

#[test]
fn the_container_is_the_view_or_the_parent() {
    let shared = hand_built();
    assert_eq!(
        lookup(&shared, TOP).container(&shared, NestedControls::Folded),
        Some(Target::View)
    );
    assert_eq!(
        lookup(&shared, INNER).container(&shared, NestedControls::Folded),
        Some(Target::Element(GROUP))
    );
    assert_eq!(
        lookup(&shared, GONE).container(&shared, NestedControls::Folded),
        None
    );
}

#[test]
fn an_action_queues_only_where_supported() {
    let shared = hand_built();
    let clickable = |node: &accesskit_consumer::NodeRef| node.is_clickable(&common_filter);
    assert!(lookup(&shared, TOP).act(&shared, Action::Click, clickable));
    assert_eq!(shared.queued(), 1);
    assert!(!lookup(&shared, TEXT).act(&shared, Action::Click, clickable));
    assert!(!lookup(&shared, GONE).act(&shared, Action::Click, |_| true));
    assert_eq!(shared.queued(), 1, "a refused action queues nothing");
}

#[test]
fn a_custom_action_queues_only_its_own() {
    let shared = hand_built();
    assert!(
        lookup(&shared, FIELD).perform(&shared, SHOW),
        "the field's own"
    );
    assert_eq!(shared.queued(), 1);
    assert!(
        !lookup(&shared, TOP).perform(&shared, SHOW),
        "another node's"
    );
    assert!(
        !lookup(&shared, FIELD).perform(&shared, INNER),
        "not an extra action"
    );
    assert!(
        !lookup(&shared, FIELD).perform(&shared, GONE),
        "a node the tree lacks"
    );
    assert!(
        !lookup(&shared, GONE).perform(&shared, SHOW),
        "a gone owner"
    );
    assert_eq!(shared.queued(), 1);
}

#[test]
fn a_panic_in_a_question_answers_nothing() {
    let shared = hand_built();
    let field = lookup(&shared, FIELD);
    take_lines();
    let answer: Option<()> = with_process_sink(record, || {
        field.ask(|_| panic!("a test panic in a question"))
    });
    assert_eq!(answer, None);
    let lines = take_lines();
    assert!(
        lines.iter().any(|(_, line)| line == "panic=element"),
        "a fixed line is logged"
    );
    assert!(!shared.is_busy(), "the question ended");
    assert_eq!(field.ask(|_| Some(1)), Some(1), "the next question answers");
}
