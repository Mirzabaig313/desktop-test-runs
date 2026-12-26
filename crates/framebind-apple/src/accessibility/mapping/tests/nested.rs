//! The controls inside a leaf where the platform lists them beside it (AppKit): where they are
//! listed, what holds them, what a hit and the focus find, and which custom actions are left.

use accesskit::{Action, Node, NodeId, Point, Rect, Role};
use accesskit_consumer::Tree;
use framebind_core::EXTRA_ACTION_CLASS;

use super::super::{
    NestedControls, extra_actions, focus_reader, holder, listed_children, node_at, read_as,
};
use super::{build, button, label, update, window, with};

const GROUP: NodeId = NodeId(1);
const FIELD: NodeId = NodeId(2);
const EYE: NodeId = NodeId(3);
const ROW: NodeId = NodeId(4);
const STAR: NodeId = NodeId(5);
const DELETE: NodeId = NodeId(6);
const WORDS: NodeId = NodeId(7);

/// A named group that holds a field with an eye button inside it, and a row with a text, a star
/// button and an extra action inside it.
fn nodes() -> Vec<(NodeId, Node)> {
    let mut group = Node::new(Role::Group);
    group.set_label("Account");
    group.set_bounds(Rect::new(0.0, 0.0, 200.0, 100.0));
    group.set_children(vec![FIELD, ROW]);
    let mut field = Node::new(Role::PasswordInput);
    field.set_label("Password");
    field.set_value("\u{2022}");
    field.add_action(Action::Click);
    field.add_action(Action::Focus);
    field.set_bounds(Rect::new(0.0, 0.0, 200.0, 40.0));
    field.set_children(vec![EYE]);
    let mut row = Node::new(Role::ListItem);
    row.set_label("Row");
    row.add_action(Action::Click);
    row.set_bounds(Rect::new(0.0, 50.0, 200.0, 90.0));
    row.set_children(vec![WORDS, STAR, DELETE]);
    let mut delete = button("Delete", Rect::new(0.0, 50.0, 200.0, 90.0));
    delete.set_class_name(EXTRA_ACTION_CLASS);
    vec![
        window(&[GROUP]),
        (GROUP, group),
        (FIELD, field),
        (EYE, button("Show", Rect::new(160.0, 0.0, 200.0, 40.0))),
        (ROW, row),
        (WORDS, label("Words", Rect::new(0.0, 50.0, 100.0, 90.0))),
        (STAR, button("Star", Rect::new(160.0, 50.0, 200.0, 90.0))),
        (DELETE, delete),
    ]
}

fn tree() -> Tree {
    build(nodes())
}

fn listed(tree: &Tree, id: NodeId) -> Vec<NodeId> {
    with(tree, id, |n| {
        listed_children(n).iter().map(|c| c.locate().0).collect()
    })
}

fn held_by(tree: &Tree, id: NodeId, nested: NestedControls) -> Option<NodeId> {
    with(tree, id, |n| holder(n, nested).map(|h| h.locate().0))
}

#[test]
fn a_leafs_controls_are_listed_after_it() {
    let tree = tree();
    assert_eq!(
        listed(&tree, GROUP),
        [FIELD, EYE, ROW, STAR],
        "the extra action and the text are not listed"
    );
    assert_eq!(listed(&tree, FIELD), [], "a leaf lists none itself");
    assert_eq!(listed(&tree, ROW), []);
}

#[test]
fn a_listed_control_is_held_by_the_leafs_holder() {
    let tree = tree();
    assert_eq!(held_by(&tree, EYE, NestedControls::Listed), Some(GROUP));
    assert_eq!(held_by(&tree, STAR, NestedControls::Listed), Some(GROUP));
    assert_eq!(held_by(&tree, FIELD, NestedControls::Listed), Some(GROUP));
    assert_eq!(
        held_by(&tree, GROUP, NestedControls::Listed),
        None,
        "the view"
    );
    assert_eq!(
        held_by(&tree, EYE, NestedControls::Folded),
        Some(FIELD),
        "folded, its parent"
    );
}

#[test]
fn a_hit_finds_a_listed_control() {
    let tree = tree();
    let at = |x: f64, y: f64, nested| {
        node_at(tree.state().root(), Point::new(x, y), nested).map(|n| n.locate().0)
    };
    assert_eq!(at(180.0, 20.0, NestedControls::Listed), Some(EYE));
    assert_eq!(at(180.0, 20.0, NestedControls::Folded), Some(FIELD));
    assert_eq!(at(20.0, 20.0, NestedControls::Listed), Some(FIELD));
    assert_eq!(at(180.0, 70.0, NestedControls::Listed), Some(STAR));
    assert_eq!(
        at(20.0, 70.0, NestedControls::Listed),
        Some(ROW),
        "a text inside a row is the row"
    );
}

#[test]
fn the_custom_actions_left_are_the_extra_ones() {
    let tree = tree();
    let names = |id| {
        with(&tree, id, |n| {
            extra_actions(n).map(|(id, _)| id).collect::<Vec<_>>()
        })
    };
    assert_eq!(names(FIELD), [], "the eye is an element of its own");
    assert_eq!(names(ROW), [DELETE]);
}

#[test]
fn the_focus_is_on_the_control_inside_a_leaf() {
    let focus_on = |id: NodeId| {
        let mut with_focus = update(nodes());
        with_focus.focus = id;
        let tree = Tree::new(with_focus, true);
        let node = tree.state().focus().expect("a focus");
        let reader = focus_reader(&node, NestedControls::Listed).map(|n| n.locate().0);
        if reader != Some(super::ROOT) {
            let folded = focus_reader(&node, NestedControls::Folded).map(|n| n.locate().0);
            assert_ne!(folded, Some(GROUP), "UIKit's focus is on no container");
        }
        reader
    };
    assert_eq!(focus_on(EYE), Some(EYE));
    assert_eq!(focus_on(FIELD), Some(FIELD));
    assert_eq!(focus_on(GROUP), Some(GROUP), "a container is an element");
    assert_eq!(focus_on(super::ROOT), Some(super::ROOT), "the view");
}

#[test]
fn a_text_is_read_as_its_row() {
    let tree = tree();
    let reader = with(&tree, WORDS, |n| {
        read_as(n, NestedControls::Listed).map(|r| r.locate().0)
    });
    assert_eq!(reader, Some(ROW));
}

/// A swipe row's owner: a list item with no name around the row a person reads. UIKit has no
/// element for a container, and AppKit's would be a group with nothing to say.
#[test]
fn a_nameless_row_is_seen_through() {
    let list = |name: Option<&str>, focusable: bool| {
        let mut owner = Node::new(Role::ListItem);
        if let Some(name) = name {
            owner.set_label(name);
        }
        if focusable {
            owner.add_action(Action::Focus);
        }
        owner.set_bounds(Rect::new(0.0, 50.0, 200.0, 90.0));
        owner.set_children(vec![STAR]);
        let mut holder = Node::new(Role::List);
        holder.set_label("Rows");
        holder.set_bounds(Rect::new(0.0, 0.0, 200.0, 100.0));
        holder.set_children(vec![ROW]);
        build(vec![
            window(&[GROUP]),
            (GROUP, holder),
            (ROW, owner),
            (STAR, button("Star", Rect::new(0.0, 50.0, 200.0, 90.0))),
        ])
    };
    let nameless = list(None, false);
    assert_eq!(listed(&nameless, GROUP), [STAR]);
    assert_eq!(
        held_by(&nameless, STAR, NestedControls::Listed),
        Some(GROUP)
    );
    assert_eq!(
        held_by(&nameless, STAR, NestedControls::Folded),
        Some(ROW),
        "UIKit asks for the container it was given"
    );
    for kept in [list(Some("Card"), false), list(None, true)] {
        assert_eq!(
            listed(&kept, GROUP),
            [ROW],
            "a name or a focus makes it one"
        );
        assert_eq!(held_by(&kept, STAR, NestedControls::Listed), Some(ROW));
    }
}

/// A nameless group that is modal keeps its element: seen through, its controls would lose the
/// mark that the rest of the window is behind them.
#[test]
fn a_nameless_modal_group_is_never_seen_through() {
    let tree = |modal: bool| {
        let mut owner = Node::new(Role::Group);
        if modal {
            owner.set_modal();
        }
        owner.set_bounds(Rect::new(0.0, 50.0, 200.0, 90.0));
        owner.set_children(vec![STAR]);
        let mut holder = Node::new(Role::List);
        holder.set_label("Rows");
        holder.set_bounds(Rect::new(0.0, 0.0, 200.0, 100.0));
        holder.set_children(vec![ROW]);
        build(vec![
            window(&[GROUP]),
            (GROUP, holder),
            (ROW, owner),
            (STAR, button("Star", Rect::new(0.0, 50.0, 200.0, 90.0))),
        ])
    };
    assert_eq!(
        listed(&tree(false), GROUP),
        [STAR],
        "a plain one is seen through"
    );
    let modal = tree(true);
    assert_eq!(listed(&modal, GROUP), [ROW]);
    assert_eq!(held_by(&modal, STAR, NestedControls::Listed), Some(ROW));
}
