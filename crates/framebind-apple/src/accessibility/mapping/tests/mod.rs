//! The mapping's tests: hand-built trees (`shapes`), the gallery's real trees (`gallery`), and the
//! scroll directions and the notification plan here.

use accesskit::{
    Action, ActionRequest, Live, Node, NodeId, Point, Rect, Role, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_consumer::{NodeRef, Tree};
use framebind_host::testing::heap;

use super::{
    LayoutChange, NestedControls, NotificationPlan, PlanBuilder, Priority, node_at, scroll_action,
};

mod gallery;
mod nested;
mod shapes;
mod values;

pub(super) const ROOT: NodeId = NodeId(0);

/// The window at the top of every hand-built tree: 200 by 200, holding `children`.
pub(super) fn window(children: &[NodeId]) -> (NodeId, Node) {
    let mut node = Node::new(Role::Window);
    node.set_bounds(Rect::new(0.0, 0.0, 200.0, 200.0));
    node.set_children(children.to_vec());
    (ROOT, node)
}

pub(super) fn update(nodes: Vec<(NodeId, Node)>) -> TreeUpdate {
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus: ROOT,
    }
}

pub(super) fn build(nodes: Vec<(NodeId, Node)>) -> Tree {
    Tree::new(update(nodes), true)
}

/// Runs `read` on the node `id` of `tree`.
pub(super) fn with<T>(tree: &Tree, id: NodeId, read: impl FnOnce(&NodeRef) -> T) -> T {
    let node = tree
        .state()
        .node_by_tree_local_id(id, TreeId::ROOT)
        .expect("the node is in the tree");
    read(&node)
}

/// The plan `update` makes against `tree`, with `platform_focus` as UIKit's own focus.
pub(super) fn plan_of(
    tree: &mut Tree,
    update: TreeUpdate,
    platform_focus: Option<NodeId>,
) -> NotificationPlan {
    let mut builder = PlanBuilder::new(platform_focus, false);
    tree.update_and_process_changes(update, &mut builder);
    builder.finish()
}

/// A click on `node`, as an assistive technology asks for it.
pub(super) fn click(node: NodeId) -> ActionRequest {
    ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

/// The element at `point`, in the root's pixels.
pub(super) fn hit(tree: &Tree, point: Point) -> Option<NodeId> {
    node_at(tree.state().root(), point, NestedControls::Folded).map(|node| node.locate().0)
}

/// A button with a label and a click.
pub(super) fn button(label: &str, bounds: Rect) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label(label);
    node.add_action(Action::Click);
    node.set_bounds(bounds);
    node
}

/// A label with `text` as its value, as the core builds a text.
pub(super) fn label(text: &str, bounds: Rect) -> Node {
    let mut node = Node::new(Role::Label);
    node.set_value(text);
    node.set_bounds(bounds);
    node
}

const BOX: Rect = Rect::new(0.0, 0.0, 100.0, 40.0);

fn live_label(text: &str, live: Live) -> Node {
    let mut node = label(text, BOX);
    node.set_live(live);
    node
}

#[test]
fn scroll_up_asks_scroll_down() {
    // UIKit's direction is where the bar moves; AccessKit's is where the content moves.
    assert_eq!(scroll_action(3), Some(Action::ScrollDown));
    assert_eq!(scroll_action(4), Some(Action::ScrollUp));
}

#[test]
fn scroll_left_and_next_ask_left() {
    assert_eq!(scroll_action(2), Some(Action::ScrollLeft));
    assert_eq!(scroll_action(5), Some(Action::ScrollLeft));
}

#[test]
fn scroll_right_and_previous_ask_right() {
    assert_eq!(scroll_action(1), Some(Action::ScrollRight));
    assert_eq!(scroll_action(6), Some(Action::ScrollRight));
}

#[test]
fn an_unknown_scroll_direction_is_refused() {
    for direction in [0, 7, -1, 100, isize::MIN, isize::MAX] {
        assert_eq!(scroll_action(direction), None, "direction {direction}");
    }
}

#[test]
fn a_live_label_change_is_announced() {
    let (a, b) = (NodeId(1), NodeId(2));
    let mut tree = build(vec![
        window(&[a, b]),
        (a, live_label("Saved", Live::Polite)),
        (b, label("Other", BOX)),
    ]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, live_label("Sent", Live::Polite))]),
        None,
    );
    assert_eq!(plan.announcements().len(), 1);
    assert_eq!(plan.announcements()[0].text(), "Sent");
    assert_eq!(plan.announcements()[0].priority(), Priority::Low);
}

#[test]
fn an_assertive_label_has_high_priority() {
    let a = NodeId(1);
    let mut tree = build(vec![window(&[a]), (a, live_label("One", Live::Assertive))]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, live_label("Two", Live::Assertive))]),
        None,
    );
    assert_eq!(plan.announcements().len(), 1);
    assert_eq!(plan.announcements()[0].priority(), Priority::High);
}

#[test]
fn an_unchanged_live_label_is_not_repeated() {
    let a = NodeId(1);
    let mut tree = build(vec![window(&[a]), (a, live_label("Same", Live::Polite))]);
    let mut moved = live_label("Same", Live::Polite);
    moved.set_bounds(Rect::new(0.0, 10.0, 100.0, 50.0));
    let plan = plan_of(&mut tree, update(vec![(a, moved)]), None);
    assert!(plan.announcements().is_empty(), "the text did not change");
}

#[test]
fn a_new_priority_announces_the_label_again() {
    let a = NodeId(1);
    let mut tree = build(vec![window(&[a]), (a, live_label("Same", Live::Polite))]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, live_label("Same", Live::Assertive))]),
        None,
    );
    assert_eq!(plan.announcements().len(), 1);
    assert_eq!(plan.announcements()[0].priority(), Priority::High);
}

#[test]
fn a_value_only_change_plans_no_layout_change() {
    let a = NodeId(1);
    let mut field = Node::new(Role::TextInput);
    field.set_label("Name");
    field.set_value("Ann");
    field.set_bounds(BOX);
    field.add_action(Action::Click);
    let mut tree = build(vec![window(&[a]), (a, field.clone())]);
    field.set_value("Anna");
    let plan = plan_of(&mut tree, update(vec![(a, field)]), None);
    assert_eq!(plan.layout_change(), LayoutChange::None);
    assert!(plan.announcements().is_empty());
}

#[test]
fn a_bounds_change_plans_a_layout_change() {
    let a = NodeId(1);
    let mut tree = build(vec![window(&[a]), (a, button("Go", BOX))]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, button("Go", Rect::new(0.0, 50.0, 100.0, 90.0)))]),
        None,
    );
    assert_eq!(plan.layout_change(), LayoutChange::Layout);
}

#[test]
fn a_new_element_plans_a_layout_change() {
    let (a, b) = (NodeId(1), NodeId(2));
    let mut tree = build(vec![window(&[a]), (a, button("Go", BOX))]);
    let plan = plan_of(
        &mut tree,
        update(vec![window(&[a, b]), (b, button("More", BOX))]),
        None,
    );
    assert_eq!(plan.layout_change(), LayoutChange::Layout);
}

#[test]
fn an_element_in_a_generic_container_plans_layout() {
    // The container is filtered out, so only the new element's own addition says anything.
    let (group, a, b) = (NodeId(1), NodeId(2), NodeId(3));
    let wrapper = |kids: &[NodeId]| {
        let mut node = Node::new(Role::GenericContainer);
        node.set_children(kids.to_vec());
        (group, node)
    };
    let mut tree = build(vec![
        window(&[group]),
        wrapper(&[a]),
        (a, button("One", BOX)),
    ]);
    let plan = plan_of(
        &mut tree,
        update(vec![wrapper(&[a, b]), (b, button("Two", BOX))]),
        None,
    );
    assert_eq!(plan.layout_change(), LayoutChange::Layout);
}

#[test]
fn a_removed_element_is_listed() {
    let (a, b) = (NodeId(1), NodeId(2));
    let mut tree = build(vec![
        window(&[a, b]),
        (a, button("Go", BOX)),
        (b, button("More", BOX)),
    ]);
    let plan = plan_of(&mut tree, update(vec![window(&[a])]), None);
    assert_eq!(plan.removed(), &[b]);
    assert_eq!(plan.layout_change(), LayoutChange::Layout);
}

#[test]
fn a_hidden_subtree_lists_every_node() {
    let (group, inner) = (NodeId(1), NodeId(2));
    let mut parent = Node::new(Role::Group);
    parent.set_children(vec![inner]);
    parent.set_bounds(BOX);
    let mut tree = build(vec![
        window(&[group]),
        (group, parent.clone()),
        (inner, button("Go", BOX)),
    ]);
    parent.set_hidden();
    let plan = plan_of(&mut tree, update(vec![(group, parent)]), None);
    let mut removed = plan.removed().to_vec();
    removed.sort_by_key(|id| id.0);
    assert_eq!(removed, [group, inner]);
}

#[test]
fn a_focus_move_plans_layout_with_the_focus() {
    let (a, b) = (NodeId(1), NodeId(2));
    let mut tree = build(vec![
        window(&[a, b]),
        (a, button("One", BOX)),
        (b, button("Two", BOX)),
    ]);
    let mut moved = update(vec![]);
    moved.focus = b;
    let plan = plan_of(&mut tree, moved, Some(a));
    assert_eq!(plan.layout_change(), LayoutChange::Focus(b));
}

#[test]
fn a_move_to_the_platform_focus_plans_none() {
    let (a, b) = (NodeId(1), NodeId(2));
    let mut tree = build(vec![
        window(&[a, b]),
        (a, button("One", BOX)),
        (b, button("Two", BOX)),
    ]);
    let mut moved = update(vec![]);
    moved.focus = b;
    let plan = plan_of(&mut tree, moved, Some(b));
    assert_eq!(plan.layout_change(), LayoutChange::None);
}

#[test]
fn an_unchanged_tree_plans_nothing() {
    let a = NodeId(1);
    let nodes = || vec![window(&[a]), (a, button("Go", BOX))];
    let mut tree = build(nodes());
    let plan = plan_of(&mut tree, update(nodes()), None);
    assert!(plan.is_empty());
    assert_eq!(plan.layout_change(), LayoutChange::None);
}

#[test]
fn an_empty_plan_allocates_nothing() {
    let mut plan = None;
    let ops = heap::ops_here(|| plan = Some(PlanBuilder::new(None, false).finish()));
    assert_eq!(ops, 0, "a plan with no change holds no heap");
    assert!(plan.expect("the plan was made").is_empty());
}

#[test]
fn the_mapping_debug_prints_counts_only() {
    let a = NodeId(1);
    let mut tree = build(vec![window(&[a]), (a, live_label("Saved", Live::Polite))]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, live_label("moon-landing-words", Live::Polite))]),
        None,
    );
    assert_eq!(plan.announcements().len(), 1);
    let shown = format!("{plan:?} {:?}", plan.announcements()[0]);
    assert!(
        !shown.contains("moon-landing"),
        "no announced text in Debug"
    );
    assert!(shown.contains("announcements: 1"), "the count: {shown}");
    assert!(shown.contains("len: 18"), "the length: {shown}");
}

#[test]
fn a_clipped_live_label_stays_silent() {
    // A live label outside its scroll view's box is filtered out. Its bounds changing is no
    // news: it is not on the screen.
    let (scroll, label_id) = (NodeId(1), NodeId(2));
    let clipped = |y: f64| {
        let mut node = live_label("Saved", Live::Polite);
        node.set_bounds(Rect::new(0.0, y, 100.0, y + 40.0));
        (label_id, node)
    };
    let view = {
        let mut node = Node::new(Role::ScrollView);
        node.set_bounds(Rect::new(0.0, 0.0, 100.0, 100.0));
        node.set_clips_children();
        node.set_children(vec![label_id]);
        (scroll, node)
    };
    let mut tree = build(vec![window(&[scroll]), view, clipped(500.0)]);
    let plan = plan_of(&mut tree, update(vec![clipped(600.0)]), None);
    assert!(
        plan.announcements().is_empty(),
        "a node that stays out does not speak"
    );
    assert!(plan.is_empty());
}

#[test]
fn a_dropped_announcement_node_plans_nothing() {
    // An announcement was never an element, so the filter dropping it removes none.
    let a = NodeId(1);
    let mut announcement = label("Saved", Rect::ZERO);
    announcement.set_live(Live::Polite);
    announcement.set_touch_transparent();
    let mut tree = build(vec![window(&[a]), (a, announcement)]);
    let plan = plan_of(
        &mut tree,
        update(vec![(a, Node::new(Role::GenericContainer))]),
        None,
    );
    assert!(plan.is_empty(), "no removal, no layout change: {plan:?}");
}
