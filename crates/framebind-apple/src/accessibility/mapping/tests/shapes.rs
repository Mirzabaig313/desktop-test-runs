// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The mapping on hand-built trees: a scroll stop with text, an announcement, a modal dialog, a
//! swipe row in the shape the probe used (P6: a clickable item with a button over its box, which
//! the gallery's own rows do not have), and the roles, labels, values and frames of the other
//! nodes. The hit tests start from shapes of the reference crate's tests.

use accesskit::{Action, Live, Node, NodeId, Point, Rect, Role, Toggled};
use accesskit_consumer::Tree;
use framebind_core::EXTRA_ACTION_CLASS;
use framebind_host::testing::heap;

use super::super::{
    BULLET, ContainerKind, ElementRule, Frame, LayoutChange, TraitSet, container_kind,
    custom_actions, element_children, frame, hint, is_modal_group, label, screen_rect, traits,
    value,
};
use super::{BOX, ROOT, build, button, hit, label as label_node, plan_of, update, window, with};

const A: NodeId = NodeId(1);
const B: NodeId = NodeId(2);
const C: NodeId = NodeId(3);
const D: NodeId = NodeId(4);
const E: NodeId = NodeId(5);

fn node_with(role: Role, set: impl FnOnce(&mut Node)) -> Node {
    let mut node = Node::new(role);
    node.set_bounds(BOX);
    set(&mut node);
    node
}

fn rule_of(tree: &Tree, id: NodeId) -> ElementRule {
    with(tree, id, ElementRule::of)
}

fn traits_of(role: Role, set: impl FnOnce(&mut Node)) -> TraitSet {
    let tree = build(vec![window(&[A]), (A, node_with(role, set))]);
    with(&tree, A, traits)
}

/// A scroll stop as the core builds one: a focus stop with text in a generic container.
fn text_scroll_stop() -> Tree {
    let mut stop = node_with(Role::ScrollView, |n| {
        n.add_action(Action::Focus);
        n.set_clips_children();
        n.set_children(vec![B]);
    });
    stop.set_bounds(Rect::new(0.0, 0.0, 200.0, 200.0));
    let mut group = Node::new(Role::GenericContainer);
    group.set_children(vec![C, D]);
    build(vec![
        window(&[A]),
        (A, stop),
        (B, group),
        (C, label_node("First paragraph", BOX)),
        (D, label_node("Second paragraph", BOX)),
    ])
}

#[test]
fn a_focus_stop_with_labels_is_a_container() {
    let tree = text_scroll_stop();
    assert_eq!(rule_of(&tree, A), ElementRule::Container);
    assert_eq!(rule_of(&tree, C), ElementRule::Leaf);
    let ids: Vec<NodeId> = with(&tree, A, |n| {
        element_children(n).map(|c| c.locate().0).collect()
    });
    assert_eq!(ids, [C, D], "the paragraphs are reachable");
}

#[test]
fn a_focus_stop_without_children_is_a_leaf() {
    let stop = node_with(Role::ScrollView, |n| n.add_action(Action::Focus));
    let tree = build(vec![window(&[A]), (A, stop)]);
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
}

/// A swipe row in the shape the probe used (P6): a list item with a click, its text, and a button
/// over its box for each extra action, the buttons last. `nested` holds nodes under the extras.
fn swipe_row(extras: Vec<(NodeId, Node)>, nested: Vec<(NodeId, Node)>) -> Tree {
    let mut row = node_with(Role::ListItem, |n| {
        n.add_action(Action::Click);
        n.set_label("Row 1");
    });
    let mut kids = vec![B];
    kids.extend(extras.iter().map(|(id, _)| *id));
    row.set_children(kids);
    let mut nodes = vec![
        window(&[A]),
        (A, row),
        (B, label_node("Row 1 subtitle", BOX)),
    ];
    nodes.extend(extras);
    nodes.extend(nested);
    build(nodes)
}

fn actions_of(tree: &Tree) -> Vec<(NodeId, String)> {
    with(tree, A, |n| custom_actions(n).collect())
}

#[test]
fn extra_action_buttons_become_custom_actions() {
    let mut inert = Node::new(Role::Button);
    inert.set_label("Inert");
    inert.set_bounds(BOX);
    let mut link = Node::new(Role::Link);
    link.set_label("Open");
    link.add_action(Action::Click);
    link.set_bounds(BOX);
    let tree = swipe_row(
        vec![(C, button("Delete", BOX)), (D, inert), (E, link)],
        vec![],
    );
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
    assert_eq!(
        with(&tree, A, |n| element_children(n).count()),
        0,
        "a leaf hides its descendants"
    );
    assert_eq!(actions_of(&tree), [(C, "Delete".to_owned())]);
}

/// The button the core makes for an extra action, over the owner's box.
fn extra_action(label: &str) -> Node {
    let mut node = button(label, BOX);
    node.set_class_name(EXTRA_ACTION_CLASS);
    node
}

/// An element of role `owner` with the extra actions [`D`] "Delete" and [`E`] "Archive", whose
/// other children are `others`, with `nested` somewhere below those, all over the same box.
fn owner_of_extras(owner: Role, others: Vec<(NodeId, Node)>, nested: Vec<(NodeId, Node)>) -> Tree {
    let mut kids: Vec<NodeId> = others.iter().map(|(id, _)| *id).collect();
    kids.extend([D, E]);
    let mut nodes = vec![
        window(&[A]),
        (A, node_with(owner, |n| n.set_children(kids))),
        (D, extra_action("Delete")),
        (E, extra_action("Archive")),
    ];
    nodes.extend(others);
    nodes.extend(nested);
    build(nodes)
}

/// The middle of [`BOX`], where every node of [`owner_of_extras`] is.
fn middle() -> Point {
    Point::new((BOX.x0 + BOX.x1) / 2.0, (BOX.y0 + BOX.y1) / 2.0)
}

fn children_of(tree: &Tree, id: NodeId) -> Vec<NodeId> {
    with(tree, id, |n| {
        element_children(n).map(|c| c.locate().0).collect()
    })
}

#[test]
fn a_lone_leaf_takes_its_owners_extra_actions() {
    // The owner is a group, or a generic container, which is no node of UIKit's tree.
    for owner in [Role::Group, Role::GenericContainer] {
        let tree = owner_of_extras(owner, vec![(B, button("Row", BOX))], vec![]);
        assert_eq!(rule_of(&tree, D), ElementRule::Hidden, "{owner:?}");
        assert_eq!(rule_of(&tree, E), ElementRule::Hidden, "{owner:?}");
        let actions: Vec<(NodeId, String)> = with(&tree, B, |n| custom_actions(n).collect());
        assert_eq!(
            actions,
            [(D, "Delete".to_owned()), (E, "Archive".to_owned())],
            "{owner:?}"
        );
        let above = if owner == Role::Group { A } else { ROOT };
        assert_eq!(children_of(&tree, above), [B], "{owner:?}");
        assert_eq!(hit(&tree, middle()), Some(B), "{owner:?}");
    }
}

#[test]
fn an_extra_action_with_no_lone_leaf_stays() {
    // Two other elements: neither can speak for the owner.
    let tree = owner_of_extras(
        Role::Group,
        vec![(B, button("One", BOX)), (C, button("Two", BOX))],
        vec![],
    );
    assert_eq!(children_of(&tree, A), [B, C, D, E]);
    assert_eq!(rule_of(&tree, D), ElementRule::Leaf);
    for leaf in [B, C] {
        assert_eq!(with(&tree, leaf, |n| custom_actions(n).count()), 0);
    }
    assert_eq!(hit(&tree, middle()), Some(C), "the element, not the action");
    // One other child, a container: its own elements are more than one thing.
    let list = node_with(Role::List, |n| n.set_children(vec![C]));
    let inside = vec![(C, button("In", BOX))];
    let tree = owner_of_extras(Role::Group, vec![(B, list)], inside);
    assert_eq!(rule_of(&tree, B), ElementRule::Container);
    assert_eq!(children_of(&tree, A), [B, D, E]);
    assert_eq!(with(&tree, C, |n| custom_actions(n).count()), 0);
    // No other child.
    let tree = owner_of_extras(Role::Group, vec![], vec![]);
    assert_eq!(children_of(&tree, A), [D, E]);
}

#[test]
fn a_container_has_no_custom_actions() {
    let tree = text_scroll_stop();
    assert!(actions_of(&tree).is_empty());
}

#[test]
fn custom_actions_keep_tree_order() {
    // Ids out of order, and two buttons inside a group.
    let wrapper = node_with(Role::Group, |n| n.set_children(vec![NodeId(9), NodeId(10)]));
    let tree = swipe_row(
        vec![
            (NodeId(7), button("Archive", BOX)),
            (NodeId(8), wrapper),
            (NodeId(3), button("Delete", BOX)),
        ],
        vec![
            (NodeId(9), button("Mute", BOX)),
            (NodeId(10), button("Pin", BOX)),
        ],
    );
    let labels: Vec<String> = actions_of(&tree).into_iter().map(|(_, l)| l).collect();
    assert_eq!(labels, ["Archive", "Mute", "Pin", "Delete"]);
}

#[test]
fn a_modal_dialog_is_a_modal_group() {
    let modal = node_with(Role::Dialog, |n| n.set_modal());
    let plain = node_with(Role::Dialog, |_| {});
    let tree = build(vec![window(&[A, B]), (A, modal), (B, plain)]);
    assert!(with(&tree, A, is_modal_group));
    assert_eq!(with(&tree, A, container_kind), ContainerKind::SemanticGroup);
    assert!(!with(&tree, B, is_modal_group));
    assert_eq!(with(&tree, B, container_kind), ContainerKind::None);
}

#[test]
fn a_zero_size_live_label_is_no_element() {
    let announcement = |bounds: Rect| {
        let mut n = label_node("Saved", bounds);
        n.set_live(Live::Polite);
        n.set_touch_transparent();
        n
    };
    let tree = build(vec![
        window(&[A, B]),
        (A, announcement(Rect::ZERO)),
        (B, announcement(BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Hidden);
    assert_eq!(
        rule_of(&tree, B),
        ElementRule::Leaf,
        "a live label with a size shows"
    );
    let listed: Vec<NodeId> = with(&tree, ROOT, |n| {
        element_children(n).map(|c| c.locate().0).collect()
    });
    assert_eq!(listed, [B], "the announcement is not listed");
}

#[test]
fn an_announcement_is_planned_though_hidden() {
    let mut tree = build(vec![window(&[A]), (A, button("Go", BOX))]);
    let mut announcement = label_node("Saved", Rect::ZERO);
    announcement.set_live(Live::Assertive);
    announcement.set_touch_transparent();
    let plan = plan_of(
        &mut tree,
        update(vec![window(&[A, B]), (B, announcement)]),
        None,
    );
    assert_eq!(plan.announcements().len(), 1);
    assert_eq!(plan.announcements()[0].text(), "Saved");
    assert_eq!(
        plan.layout_change(),
        LayoutChange::None,
        "a node that is no element moves nothing"
    );
}

#[test]
fn a_removed_announcement_plans_nothing() {
    let mut announcement = label_node("Saved", Rect::ZERO);
    announcement.set_live(Live::Polite);
    announcement.set_touch_transparent();
    let mut tree = build(vec![
        window(&[A, B]),
        (A, button("Go", BOX)),
        (B, announcement),
    ]);
    let plan = plan_of(&mut tree, update(vec![window(&[A])]), None);
    assert!(plan.is_empty(), "it leaves the tree as quietly as it came");
}

#[test]
fn a_disabled_button_is_not_enabled() {
    let off = traits_of(Role::Button, Node::set_disabled);
    assert!(off.contains(TraitSet::NOT_ENABLED) && off.contains(TraitSet::BUTTON));
    assert!(!traits_of(Role::Button, |_| {}).contains(TraitSet::NOT_ENABLED));
}

#[test]
fn a_switch_is_a_toggle_with_its_value() {
    for (state, text) in [
        (Toggled::True, "1"),
        (Toggled::False, "0"),
        (Toggled::Mixed, "2"),
    ] {
        let node = node_with(Role::Switch, |n| {
            n.set_toggled(state);
            n.add_action(Action::Click);
        });
        let tree = build(vec![window(&[A]), (A, node)]);
        let t = with(&tree, A, traits);
        assert!(t.contains(TraitSet::BUTTON) && t.contains(TraitSet::TOGGLE));
        assert_eq!(with(&tree, A, value).as_deref(), Some(text));
    }
}

#[test]
fn a_mixed_checkbox_has_the_value_two() {
    for (state, text) in [
        (Toggled::False, "0"),
        (Toggled::True, "1"),
        (Toggled::Mixed, "2"),
    ] {
        let node = node_with(Role::CheckBox, |n| n.set_toggled(state));
        let tree = build(vec![window(&[A]), (A, node)]);
        assert_eq!(with(&tree, A, value).as_deref(), Some(text), "{state:?}");
    }
}

#[test]
fn roles_map_to_traits() {
    let cases = [
        (Role::Button, TraitSet::BUTTON),
        (Role::DefaultButton, TraitSet::BUTTON),
        (Role::CheckBox, TraitSet::BUTTON),
        (Role::RadioButton, TraitSet::BUTTON),
        (Role::Tab, TraitSet::BUTTON),
        (Role::Link, TraitSet::LINK),
        (Role::Image, TraitSet::IMAGE),
        (Role::Label, TraitSet::STATIC_TEXT),
        (Role::Heading, TraitSet::HEADER),
        (Role::Slider, TraitSet::ADJUSTABLE),
        (Role::SpinButton, TraitSet::ADJUSTABLE),
        (Role::SearchInput, TraitSet::SEARCH_FIELD),
        (Role::Group, TraitSet::NONE),
        (Role::TextInput, TraitSet::NONE),
    ];
    for (role, expected) in cases {
        assert_eq!(traits_of(role, |_| {}), expected, "{role:?}");
    }
}

#[test]
fn state_flags_map_to_traits() {
    assert!(traits_of(Role::ListItem, |n| n.set_selected(true)).contains(TraitSet::SELECTED));
    assert!(!traits_of(Role::ListItem, |n| n.set_selected(false)).contains(TraitSet::SELECTED));
    assert!(
        traits_of(Role::Label, |n| n.set_live(Live::Polite)).contains(TraitSet::UPDATES_FREQUENTLY)
    );
    assert!(traits_of(Role::ProgressIndicator, |_| {}).contains(TraitSet::UPDATES_FREQUENTLY));
    assert!(
        traits_of(Role::Group, Node::set_touch_transparent)
            .contains(TraitSet::ALLOWS_DIRECT_INTERACTION)
    );
    assert_eq!(traits_of(Role::Group, |_| {}), TraitSet::NONE);
}

#[test]
fn a_clickable_list_item_is_a_button() {
    // A row that opens a page or picks an item answers a click, so VoiceOver says "button".
    let row = traits_of(Role::ListItem, |n| n.add_action(Action::Click));
    assert_eq!(row, TraitSet::BUTTON);
    // The state traits add to it, as they do on a button.
    let chosen = traits_of(Role::ListItem, |n| {
        n.add_action(Action::Click);
        n.set_selected(true);
    });
    assert_eq!(chosen, TraitSet::BUTTON | TraitSet::SELECTED);
    let off = traits_of(Role::ListItem, |n| {
        n.add_action(Action::Click);
        n.set_disabled();
    });
    assert_eq!(off, TraitSet::BUTTON | TraitSet::NOT_ENABLED);
}

#[test]
fn a_plain_list_item_has_no_button_trait() {
    assert_eq!(traits_of(Role::ListItem, |_| {}), TraitSet::NONE);
    // The focus and a scroll are not an activation.
    for action in [Action::Focus, Action::ScrollDown, Action::Increment] {
        let plain = traits_of(Role::ListItem, |n| n.add_action(action));
        assert_eq!(plain, TraitSet::NONE, "{action:?}");
    }
}

#[test]
fn a_click_adds_the_button_to_a_list_item_only() {
    // The role's own traits stay: the rule is for list items, which have none of their own.
    let group = traits_of(Role::Group, |n| n.add_action(Action::Click));
    assert_eq!(group, TraitSet::NONE);
    let text = traits_of(Role::Label, |n| n.add_action(Action::Click));
    assert_eq!(text, TraitSet::STATIC_TEXT);
}

#[test]
fn roles_map_to_container_kinds() {
    let cases = [
        (Role::List, ContainerKind::List),
        (Role::ListBox, ContainerKind::List),
        (Role::Table, ContainerKind::DataTable),
        (Role::Grid, ContainerKind::DataTable),
        (Role::Navigation, ContainerKind::Landmark),
        (Role::Main, ContainerKind::Landmark),
        (Role::Group, ContainerKind::SemanticGroup),
        (Role::Button, ContainerKind::None),
        (Role::Window, ContainerKind::None),
    ];
    for (role, expected) in cases {
        let tree = build(vec![window(&[A]), (A, node_with(role, |_| {}))]);
        assert_eq!(with(&tree, A, container_kind), expected, "{role:?}");
    }
}

#[test]
fn leaves_hide_and_containers_list_elements() {
    let item = node_with(Role::Button, |n| {
        n.add_action(Action::Click);
        n.set_children(vec![B]);
    });
    let tree = build(vec![
        window(&[A]),
        (A, item),
        (B, label_node("Inside", BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
    assert_eq!(with(&tree, A, |n| element_children(n).count()), 0);
    assert_eq!(with(&tree, ROOT, |n| element_children(n).count()), 1);
}

#[test]
fn a_group_is_a_container_for_content() {
    let group = node_with(Role::Group, |n| n.set_children(vec![B]));
    let tree = build(vec![
        window(&[A, C]),
        (A, group),
        (B, label_node("Text", BOX)),
        (C, node_with(Role::Group, |_| {})),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Container);
    assert_eq!(rule_of(&tree, C), ElementRule::Leaf, "an empty group");
}

#[test]
fn hidden_and_generic_nodes_are_no_element() {
    let hidden = node_with(Role::Button, |n| {
        n.set_hidden();
        n.add_action(Action::Click);
    });
    let generic = Node::new(Role::GenericContainer);
    let tree = build(vec![window(&[A, B]), (A, hidden), (B, generic)]);
    assert_eq!(rule_of(&tree, A), ElementRule::Hidden);
    assert_eq!(rule_of(&tree, B), ElementRule::Hidden);
}

#[test]
fn a_value_makes_a_leaf() {
    let slider = node_with(Role::Slider, |n| {
        n.set_numeric_value(0.5);
        n.set_children(vec![B]);
    });
    let tree = build(vec![
        window(&[A]),
        (A, slider),
        (B, label_node("Knob", BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
}

#[test]
fn a_text_value_makes_a_leaf() {
    // No action, but a value: read as one thing, its child only adds to it.
    let total = node_with(Role::Label, |n| {
        n.set_value("Total");
        n.set_children(vec![B]);
    });
    let tree = build(vec![
        window(&[A]),
        (A, total),
        (B, label_node("Inside", BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
}

#[test]
fn a_toggle_makes_a_leaf() {
    let flag = node_with(Role::Group, |n| {
        n.set_toggled(Toggled::True);
        n.set_children(vec![B]);
    });
    let tree = build(vec![
        window(&[A]),
        (A, flag),
        (B, label_node("Inside", BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Leaf);
}

#[test]
fn a_group_with_a_grandchild_is_a_container() {
    let outer = node_with(Role::Group, |n| n.set_children(vec![B]));
    let inner = node_with(Role::Group, |n| n.set_children(vec![C]));
    let tree = build(vec![
        window(&[A]),
        (A, outer),
        (B, inner),
        (C, label_node("Deep", BOX)),
    ]);
    assert_eq!(rule_of(&tree, A), ElementRule::Container);
    let empty_inner = node_with(Role::Group, |_| {});
    let outer = node_with(Role::Group, |n| n.set_children(vec![B]));
    let tree = build(vec![window(&[A]), (A, outer), (B, empty_inner)]);
    assert_eq!(
        rule_of(&tree, A),
        ElementRule::Leaf,
        "nothing below it can be reached"
    );
}

#[test]
fn a_label_node_reads_its_value_as_label() {
    let tree = build(vec![window(&[A]), (A, label_node("Hello", BOX))]);
    assert_eq!(with(&tree, A, label).as_deref(), Some("Hello"));
    assert_eq!(
        with(&tree, A, value),
        None,
        "its text is the label, not a value"
    );
}

#[test]
fn label_value_and_hint_read_their_fields() {
    let field = node_with(Role::TextInput, |n| {
        n.set_label("Name");
        n.set_value("Ann");
        n.set_description("Needed");
    });
    let slider = node_with(Role::Slider, |n| n.set_numeric_value(0.5));
    let tree = build(vec![window(&[A, B]), (A, field), (B, slider)]);
    assert_eq!(with(&tree, A, label).as_deref(), Some("Name"));
    assert_eq!(with(&tree, A, value).as_deref(), Some("Ann"));
    assert_eq!(with(&tree, A, hint).as_deref(), Some("Needed"));
    assert_eq!(with(&tree, B, value).as_deref(), Some("0.5"));
    assert_eq!(with(&tree, B, hint), None);
}

#[test]
fn a_raw_secret_value_is_masked() {
    // A tree the core never builds: a password input that holds the raw text, with distinct
    // characters and with one repeated character, which the consumer leaves as it is.
    for raw in ["tr0ub4dor", "aaaaaaaa"] {
        let field = node_with(Role::PasswordInput, |n| {
            n.set_label("Password");
            n.set_value(raw);
        });
        let tree = build(vec![window(&[A]), (A, field)]);
        let shown = with(&tree, A, value).expect("a password input has a value");
        let bullets =
            shown.chars().count() == raw.chars().count() && shown.chars().all(|c| c == BULLET);
        assert!(
            bullets,
            "every character of the value is a bullet ({} chars)",
            raw.len()
        );
        assert_eq!(with(&tree, A, label).as_deref(), Some("Password"));
    }
}

#[test]
fn screen_rect_divides_by_the_scale() {
    assert_eq!(
        screen_rect(Rect::new(20.0, 40.0, 140.0, 140.0), 2.0),
        [10.0, 20.0, 60.0, 50.0]
    );
    assert_eq!(
        screen_rect(Rect::new(3.0, 6.0, 9.0, 18.0), 3.0),
        [1.0, 2.0, 2.0, 4.0]
    );
}

#[test]
fn a_bad_scale_or_rect_is_zero() {
    let good = Rect::new(0.0, 0.0, 10.0, 10.0);
    for scale in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        assert_eq!(screen_rect(good, scale), [0.0; 4], "scale {scale}");
    }
    for bad in [
        Rect::new(f64::NAN, 0.0, 10.0, 10.0),
        Rect::new(0.0, 0.0, f64::INFINITY, 10.0),
    ] {
        assert_eq!(screen_rect(bad, 2.0), [0.0; 4]);
    }
    // Numbers that are finite but whose result is not: an overflowing width, a tiny scale.
    let wide = Rect::new(-1.5e308, 0.0, 1.5e308, 10.0);
    assert_eq!(screen_rect(wide, 1.0), [0.0; 4], "the width overflows");
    assert_eq!(
        screen_rect(good, 1e-320),
        [0.0; 4],
        "the division overflows"
    );
}

#[test]
fn a_frame_is_bounds_root_or_nothing() {
    let mut bare = Node::new(Role::Window);
    bare.set_children(vec![A, B]);
    let tree = build(vec![
        (ROOT, bare),
        (A, node_with(Role::Button, |_| {})),
        (B, Node::new(Role::Button)),
    ]);
    assert_eq!(
        with(&tree, A, |n| frame(n, 2.0)),
        Frame::Rect([0.0, 0.0, 50.0, 20.0])
    );
    assert_eq!(with(&tree, ROOT, |n| frame(n, 2.0)), Frame::ViewBounds);
    assert_eq!(with(&tree, B, |n| frame(n, 2.0)), Frame::Zero);
}

/// A list row with a delete button over its whole box, in a list.
fn row_with_delete() -> Tree {
    let mut list = node_with(Role::List, |n| n.set_children(vec![B]));
    list.set_bounds(Rect::new(0.0, 0.0, 200.0, 100.0));
    let row = node_with(Role::ListItem, |n| {
        n.add_action(Action::Click);
        n.set_label("Row");
        n.set_bounds(Rect::new(0.0, 0.0, 200.0, 50.0));
        n.set_children(vec![C, D]);
    });
    let mut delete = button("Delete", Rect::new(0.0, 0.0, 200.0, 50.0));
    delete.set_bounds(Rect::new(0.0, 0.0, 200.0, 50.0));
    build(vec![
        window(&[A]),
        (A, list),
        (B, row),
        (C, label_node("Row text", Rect::new(10.0, 5.0, 150.0, 25.0))),
        (D, delete),
    ])
}

#[test]
fn a_child_of_a_leaf_finds_the_leaf() {
    // The delete button is hit first and the row's box holds it: the answer is the row.
    let tree = row_with_delete();
    assert_eq!(hit(&tree, Point::new(100.0, 25.0)), Some(B));
    assert_eq!(
        hit(&tree, Point::new(20.0, 10.0)),
        Some(B),
        "the text inside the row too"
    );
}

#[test]
fn a_hit_on_a_container_finds_nothing() {
    let tree = row_with_delete();
    assert_eq!(
        hit(&tree, Point::new(100.0, 75.0)),
        None,
        "the list's own box is no element"
    );
}

#[test]
fn a_non_finite_point_finds_nothing() {
    // An empty window is itself a leaf, so a point that misses everything finds it: the
    // consumer's answer for a point it cannot place must not do the same.
    let tree = build(vec![window(&[])]);
    assert_eq!(hit(&tree, Point::new(500.0, 500.0)), Some(ROOT));
    for (x, y) in [
        (f64::NAN, 10.0),
        (10.0, f64::NAN),
        (f64::INFINITY, 10.0),
        (10.0, f64::NEG_INFINITY),
    ] {
        assert_eq!(hit(&tree, Point::new(x, y)), None, "point ({x}, {y})");
    }
}

#[test]
fn a_leaf_read_allocates_nothing() {
    let tree = row_with_delete();
    let mut seen = None;
    let ops = heap::ops_here(|| {
        seen = Some(with(&tree, B, |n| {
            (
                ElementRule::of(n),
                traits(n),
                container_kind(n),
                frame(n, 2.0),
                is_modal_group(n),
            )
        }));
    });
    assert_eq!(
        ops, 0,
        "reading a leaf's rule, traits, kind and frame touches no heap"
    );
    assert_eq!(seen.expect("read").0, ElementRule::Leaf);
}

#[test]
fn a_container_read_counts_its_heap() {
    // The rule asks the consumer for filtered children, and the consumer's iterator allocates;
    // the other reads do not.
    let tree = row_with_delete();
    let (mut rule, mut rest) = (None, None);
    let rule_ops = heap::ops_here(|| rule = Some(with(&tree, A, ElementRule::of)));
    let rest_ops = heap::ops_here(|| {
        rest = Some(with(&tree, A, |n| {
            (
                traits(n),
                container_kind(n),
                frame(n, 2.0),
                is_modal_group(n),
            )
        }));
    });
    assert_eq!(rule, Some(ElementRule::Container));
    assert_eq!(rule_ops, CONTAINER_RULE_OPS, "the consumer's children walk");
    assert_eq!(
        rest_ops, 0,
        "traits, kind, frame and modal check touch no heap"
    );
}

const CONTAINER_RULE_OPS: u64 = 4;

#[test]
fn extra_actions_and_a_hit_count_their_heap() {
    let tree = swipe_row(vec![(C, button("Delete", BOX))], vec![]);
    let mut found = Vec::new();
    let ops = heap::ops_here(|| found = actions_of(&tree));
    assert_eq!(found.len(), 1);
    assert_eq!(
        ops, EXTRA_ACTIONS_OPS,
        "the consumer's children walks and the label's text"
    );
    let mut at = None;
    let ops = heap::ops_here(|| at = hit(&tree, Point::new(50.0, 20.0)));
    assert_eq!(at, Some(A));
    assert_eq!(ops, HIT_OPS, "the consumer's hit stack");
}

const EXTRA_ACTIONS_OPS: u64 = 16;
const HIT_OPS: u64 = 7;

/// A password input whose text is in a run, as the core builds one, with `value` on the input
/// when there is one.
fn password_with_run(value: Option<&str>, run_text: &str) -> Tree {
    let mut field = node_with(Role::PasswordInput, |n| {
        n.set_label("Password");
        n.set_children(vec![B]);
    });
    if let Some(value) = value {
        field.set_value(value);
    }
    let mut run = Node::new(Role::TextRun);
    run.set_value(run_text);
    run.set_character_lengths(vec![1; run_text.chars().count()]);
    build(vec![window(&[A]), (A, field), (B, run)])
}

fn is_bullets(shown: &str, count: usize) -> bool {
    shown.chars().count() == count && shown.chars().all(|c| c == BULLET)
}

#[test]
fn a_password_with_runs_and_no_value_is_masked() {
    // The consumer reads such a value from the runs.
    let tree = password_with_run(None, "tr0ub4dor");
    let shown = with(&tree, A, value).expect("the runs give a value");
    assert!(is_bullets(&shown, 9), "every character is a bullet");
}

#[test]
fn a_password_whose_runs_need_no_masking_is_masked() {
    // One repeated character: the consumer takes the text for bullets already and returns it.
    let tree = password_with_run(Some("aaaaaaaa"), "aaaaaaaa");
    let shown = with(&tree, A, value).expect("the field has a value");
    assert!(is_bullets(&shown, 8), "every character is a bullet");
}
