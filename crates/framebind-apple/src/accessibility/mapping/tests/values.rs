//! The values a plan lists where the platform is told of them (AppKit), and where it is not.

use accesskit::{Action, Node, NodeId, Rect, Role, Toggled};
use accesskit_consumer::Tree;

use super::super::{LayoutChange, NotificationPlan, PlanBuilder};
use super::{button, label, update, window};

const A: NodeId = NodeId(1);
const BOX: Rect = Rect::new(0.0, 0.0, 100.0, 40.0);

/// The plan of `after` against `before`, each the one element of the window.
fn plan(before: Node, after: Node, tells_values: bool) -> NotificationPlan {
    let mut tree = Tree::new(update(vec![window(&[A]), (A, before)]), true);
    let mut builder = PlanBuilder::new(None, tells_values);
    tree.update_and_process_changes(update(vec![(A, after)]), &mut builder);
    builder.finish()
}

fn control(role: Role, set: impl FnOnce(&mut Node)) -> Node {
    let mut node = Node::new(role);
    node.set_label("Control");
    node.add_action(Action::Click);
    node.set_bounds(BOX);
    set(&mut node);
    node
}

#[test]
fn each_kind_of_value_change_is_listed() {
    let cases: [(&str, Node, Node); 4] = [
        (
            "a toggle",
            control(Role::Switch, |n| n.set_toggled(Toggled::False)),
            control(Role::Switch, |n| n.set_toggled(Toggled::True)),
        ),
        (
            "a number",
            control(Role::Slider, |n| n.set_numeric_value(1.0)),
            control(Role::Slider, |n| n.set_numeric_value(2.0)),
        ),
        (
            "a text",
            control(Role::TextInput, |n| n.set_value("Ann")),
            control(Role::TextInput, |n| n.set_value("Anna")),
        ),
        (
            "a selection",
            control(Role::Tab, |n| n.set_selected(false)),
            control(Role::Tab, |n| n.set_selected(true)),
        ),
    ];
    for (what, before, after) in cases {
        let told = plan(before.clone(), after.clone(), true);
        assert_eq!(told.values(), [A], "{what}");
        assert_eq!(told.layout_change(), LayoutChange::None, "{what}");
        assert!(!told.is_empty(), "{what}: there is something to post");
        let untold = plan(before, after, false);
        assert!(untold.is_empty(), "{what}: the iPhone is told nothing");
    }
}

#[test]
fn an_unchanged_or_read_text_lists_no_value() {
    let same = control(Role::Switch, |n| n.set_toggled(Toggled::True));
    assert!(plan(same.clone(), same, true).is_empty());
    assert!(
        plan(label("1", BOX), label("2", BOX), true).is_empty(),
        "a text on the page is no control"
    );
    assert!(
        plan(button("Show", BOX), button("Hide", BOX), true)
            .values()
            .is_empty(),
        "a name is no value"
    );
}

#[test]
fn a_focus_move_alone_moves_no_element() {
    let b = NodeId(2);
    let nodes = || {
        vec![
            window(&[A, b]),
            (A, button("A", BOX)),
            (b, button("B", BOX)),
        ]
    };
    let mut tree = Tree::new(update(nodes()), true);
    let mut moved = update(vec![]);
    moved.focus = b;
    let mut builder = PlanBuilder::new(None, true);
    tree.update_and_process_changes(moved, &mut builder);
    let plan = builder.finish();
    assert_eq!(plan.layout_change(), LayoutChange::Focus(b));
    assert!(!plan.elements_moved(), "nothing is elsewhere");

    let mut both = update(vec![(A, button("A", Rect::new(0.0, 50.0, 100.0, 90.0)))]);
    both.focus = A;
    let mut builder = PlanBuilder::new(None, true);
    tree.update_and_process_changes(both, &mut builder);
    assert!(builder.finish().elements_moved(), "one moved as well");
}
