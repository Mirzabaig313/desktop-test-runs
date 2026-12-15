//! The well-formed check, on trees the framework never builds.

use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};

use super::assert_well_formed;

fn update(nodes: Vec<(NodeId, Node)>, root: NodeId) -> TreeUpdate {
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(root)),
        tree_id: TreeId::ROOT,
        focus: root,
    }
}

#[test]
fn a_tree_with_a_root_passes() {
    assert_well_formed(&update(
        vec![(NodeId(1), Node::new(Role::Window))],
        NodeId(1),
    ));
}

#[test]
#[should_panic(expected = "")]
fn a_tree_without_its_root_panics() {
    assert_well_formed(&update(Vec::new(), NodeId(1)));
}

#[test]
#[should_panic(expected = "")]
fn a_tree_with_a_missing_child_panics() {
    let mut root = Node::new(Role::Window);
    root.push_child(NodeId(2));
    assert_well_formed(&update(vec![(NodeId(1), root)], NodeId(1)));
}
