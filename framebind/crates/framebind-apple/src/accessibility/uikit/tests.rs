//! What of the element classes runs off the main thread, on the Catalyst target: an element's
//! way to its node through `Weak<Shared>` and the decisions it makes there (its container, an
//! action, a custom action, a panic), the classes' registration against UIKit's own method
//! signatures, the trait and container-type constants, and the run-time symbol lookups.
//!
//! A harness test runs on a thread of its own, not the main thread, so no element is made here:
//! an element method answers nothing off the main thread. What a made element answers is the
//! Catalyst element test's, on the main thread.

use std::ptr::NonNull;
use std::rc::Rc;

use accesskit::{Action, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};
use accesskit_consumer::{Tree, common_filter};
use framebind_host::host::AccessibilitySync;
use framebind_host::testing::heap;
use objc2::runtime::AnyClass;
use objc2::{ClassType, sel};
use objc2_ui_kit::{
    UIAccessibilityContainerType, UIAccessibilityCustomAction, UIAccessibilityElement,
    UIAccessibilityTraitAdjustable, UIAccessibilityTraitAllowsDirectInteraction,
    UIAccessibilityTraitButton, UIAccessibilityTraitHeader, UIAccessibilityTraitImage,
    UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText,
    UIAccessibilityTraitUpdatesFrequently,
};

use super::actions::CustomAction;
use super::element::{Element, ElementIvars, container_type, uikit_traits};
use super::lookup::Lookup;
use super::symbols;
use crate::accessibility::mapping::{ContainerKind, ElementRule, TraitSet, label};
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

/// Every UIKit trait constant `uikit_traits` maps, read from UIKit.
fn constants() -> [(TraitSet, u64); 11] {
    // SAFETY: each is a UIKit `const` global of type `UIAccessibilityTraits` that every iOS
    // version this crate runs on defines (iOS 6 or earlier); reading one copies a `u64`.
    unsafe {
        [
            (TraitSet::BUTTON, UIAccessibilityTraitButton),
            (TraitSet::LINK, UIAccessibilityTraitLink),
            (TraitSet::IMAGE, UIAccessibilityTraitImage),
            (TraitSet::STATIC_TEXT, UIAccessibilityTraitStaticText),
            (TraitSet::HEADER, UIAccessibilityTraitHeader),
            (TraitSet::ADJUSTABLE, UIAccessibilityTraitAdjustable),
            (TraitSet::SEARCH_FIELD, UIAccessibilityTraitSearchField),
            (TraitSet::NOT_ENABLED, UIAccessibilityTraitNotEnabled),
            (TraitSet::SELECTED, UIAccessibilityTraitSelected),
            (
                TraitSet::UPDATES_FREQUENTLY,
                UIAccessibilityTraitUpdatesFrequently,
            ),
            (
                TraitSet::ALLOWS_DIRECT_INTERACTION,
                UIAccessibilityTraitAllowsDirectInteraction,
            ),
        ]
    }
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

/// Registration checks each overridden method against the superclass's signature in a debug
/// build, and panics on a mismatch.
#[test]
fn the_classes_register_with_uikits_signatures() {
    let element: &AnyClass = Element::class();
    assert_eq!(element.superclass(), Some(UIAccessibilityElement::class()));
    // The class's own methods only: `instance_method` would also find the superclass's.
    let own: Vec<_> = element
        .instance_methods()
        .iter()
        .map(|m| m.name())
        .collect();
    for selector in [
        sel!(accessibilityContainer),
        sel!(setAccessibilityContainer:),
        sel!(isAccessibilityElement),
        sel!(accessibilityLabel),
        sel!(accessibilityValue),
        sel!(accessibilityHint),
        sel!(accessibilityTraits),
        sel!(accessibilityFrame),
        sel!(accessibilityElements),
        sel!(accessibilityContainerType),
        sel!(accessibilityViewIsModal),
        sel!(accessibilityCustomActions),
        sel!(isSecureTextEntry),
        sel!(accessibilityActivate),
        sel!(accessibilityIncrement),
        sel!(accessibilityDecrement),
        sel!(accessibilityScroll:),
        sel!(performCustomAction:),
        sel!(accessibilityElementDidBecomeFocused),
        sel!(accessibilityElementDidLoseFocus),
    ] {
        assert!(own.contains(&selector), "the element defines {selector:?}");
    }
    assert!(
        std::mem::needs_drop::<Element>(),
        "the element's Drop releases its lookup"
    );
    let action: &AnyClass = CustomAction::class();
    assert_eq!(
        action.superclass(),
        Some(UIAccessibilityCustomAction::class())
    );
}

#[test]
fn each_trait_maps_to_its_uikit_constant() {
    for (bit, constant) in constants() {
        assert_eq!(uikit_traits(bit), constant, "{bit:?}");
    }
    let all = constants()
        .iter()
        .fold(TraitSet::NONE, |set, (bit, _)| set | *bit);
    let expected = constants()
        .iter()
        .fold(0, |sum, (_, constant)| sum | constant);
    assert_eq!(uikit_traits(all), expected, "every bit at once");
    assert_eq!(uikit_traits(TraitSet::NONE), 0);
    assert_eq!(
        uikit_traits(TraitSet::TOGGLE),
        symbols::toggle_trait(),
        "the toggle trait is the looked-up one"
    );
    let ops = heap::ops_here(|| {
        uikit_traits(all | TraitSet::TOGGLE);
    });
    assert_eq!(ops, 0, "the mapping allocates nothing");
}

#[test]
fn each_container_kind_maps_to_its_type() {
    for (kind, expected) in [
        (ContainerKind::None, UIAccessibilityContainerType::None),
        (ContainerKind::List, UIAccessibilityContainerType::List),
        (
            ContainerKind::DataTable,
            UIAccessibilityContainerType::DataTable,
        ),
        (
            ContainerKind::Landmark,
            UIAccessibilityContainerType::Landmark,
        ),
        (
            ContainerKind::SemanticGroup,
            UIAccessibilityContainerType::SemanticGroup,
        ),
    ] {
        assert_eq!(container_type(kind), expected, "{kind:?}");
    }
}

/// This Mac's Catalyst has the iOS 17 symbols; an iOS 16 device lacks them, which the lookup of
/// a name no library defines stands for.
#[test]
fn the_ios_17_symbols_are_found_by_name() {
    assert_ne!(symbols::toggle_trait(), 0, "the toggle trait");
    assert!(symbols::priority_key().is_some(), "the priority key");
    assert!(symbols::priority_high().is_some(), "the high priority");
    assert!(symbols::constant_address(c"FramebindNoSuchSymbol").is_none());
    assert!(symbols::string_at(0).is_none(), "an absent string");
    let high = symbols::priority_high().map(|value| value.to_string());
    assert_eq!(high.as_deref(), Some("UIAccessibilityPriorityHigh"));
}

/// `objc2` drops ivars before the superclass's `dealloc`, which can call an element's methods
/// again: the ivars must stay valid then, so they have no drop glue.
#[test]
fn the_element_ivars_have_no_drop_glue() {
    assert!(!std::mem::needs_drop::<ElementIvars>());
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
    assert_eq!(lookup(&shared, TOP).container(&shared), Some(Target::View));
    assert_eq!(
        lookup(&shared, INNER).container(&shared),
        Some(Target::Element(GROUP))
    );
    assert_eq!(lookup(&shared, GONE).container(&shared), None);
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
