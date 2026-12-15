//! `TestApp`'s view of the accessibility tree: finders, and actions as a screen reader sends
//! them.

use accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate};

use crate::app::TestApp;
use crate::finder::{Finder, FoundNode};

/// The most labels a failure message lists, so a large tree cannot flood a test log.
const MAX_LISTED_LABELS: usize = 12;

#[cfg(test)]
mod tests;

/// Builds the platform side's tree from `update`, which panics on a malformed one, as a
/// platform adapter would.
fn assert_well_formed(update: &TreeUpdate) {
    drop(accesskit_consumer::Tree::new(update.clone(), false));
}

impl TestApp {
    /// The accessibility tree, built the first time it is asked for and again whenever the app
    /// reports a change of it, as a host does ([`App::take_accessibility_change`](framebind_core::App::take_accessibility_change)), and kept
    /// until then. A change of semantics is reported at once; one of layout, text or scroll
    /// position waits for the frame that paints it, so a test that changed state calls
    /// [`frame`](Self::frame) or [`settle`](Self::settle) first.
    ///
    /// Building the tree hands the waiting [announcements](framebind_core::announce) over, as it
    /// does on a phone: a test of announcements reads
    /// `AppCounts::of(app).pending_announcements` before any finder builds the tree. Each build
    /// is also checked as a platform adapter would take it.
    ///
    /// # Panics
    ///
    /// When the tree is malformed.
    pub fn tree(&mut self) -> &TreeUpdate {
        // Asked on every call, as a host does after a frame: it takes the app's note of a change.
        let changed = self.app.take_accessibility_change();
        let update = match self.tree.take() {
            Some(update) if !changed => update,
            _ => {
                let update = self.app.accessibility_tree();
                assert_well_formed(&update);
                update
            }
        };
        self.tree.insert(update)
    }

    /// Every node the finder matches, in tree order.
    pub fn nodes(&mut self, find: &Finder) -> Vec<FoundNode> {
        self.tree()
            .nodes
            .iter()
            .filter(|(_, node)| find.matches(node))
            .map(|(id, node)| FoundNode::of(*id, node))
            .collect()
    }

    /// The one node the finder matches.
    ///
    /// # Panics
    ///
    /// When no node matches (the message lists the labels or the nodes of that role the tree
    /// has), or more than one does (the message says so; a role picks one when the nodes differ
    /// in it).
    pub fn node(&mut self, find: &Finder) -> FoundNode {
        let found = self.nodes(find);
        let count = found.len();
        match found.into_iter().next() {
            Some(node) if count == 1 => node,
            Some(_) => panic!("{}", ambiguous(find, count)),
            None => panic!("{}", self.missing(find)),
        }
    }

    /// Whether any node matches the finder.
    pub fn shows(&mut self, find: &Finder) -> bool {
        !self.nodes(find).is_empty()
    }

    /// The value of the one node the finder matches, as a screen reader reads it with the label.
    /// A failure message never prints it.
    ///
    /// # Panics
    ///
    /// As [`node`](Self::node).
    pub fn value_of(&mut self, find: &Finder) -> Option<String> {
        let id = self.node(find).id;
        self.tree()
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == id)
            .and_then(|(_, node)| node.value().map(str::to_owned))
    }

    /// Sends `Action::Click` to the one node the finder matches, as a screen reader does.
    ///
    /// # Panics
    ///
    /// As [`node`](Self::node), and when the app refuses the click (a disabled element, or one
    /// that is not clickable).
    pub fn accessibility_click(&mut self, find: &Finder) {
        let id = self.node(find).id;
        assert!(
            self.send(id, Action::Click),
            "the click on {} was refused",
            find.describe()
        );
    }

    /// Sends `action` to the one node the finder matches and returns the app's answer: false
    /// when it refuses, for the negative tests of a rejected action.
    ///
    /// # Panics
    ///
    /// As [`node`](Self::node).
    pub fn accessibility_action(&mut self, find: &Finder, action: Action) -> bool {
        let id = self.node(find).id;
        self.send(id, action)
    }

    fn send(&mut self, target_node: NodeId, action: Action) -> bool {
        self.app.accessibility_action(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })
    }

    /// The failure message for a finder that matched nothing, with what the tree has instead.
    fn missing(&mut self, find: &Finder) -> String {
        let head = format!("no node with {}", find.describe());
        let nodes = &self.tree().nodes;
        if let Some(role) = find.wanted_role() {
            if find.wanted_label().is_none() {
                return head;
            }
            // The labels of the nodes of that role: what the test may have meant.
            let same: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == role).collect();
            if same.is_empty() {
                return format!("{head}; no node has role {role:?}");
            }
            let labels = listed(same.iter().map(|(_, n)| n.label()));
            let count = same.len();
            let verb = if count == 1 { "node has" } else { "nodes have" };
            return format!("{head}; {count} {verb} role {role:?}: {labels}");
        }
        let labels = listed(nodes.iter().map(|(_, n)| n.label()));
        if labels.is_empty() {
            return format!("{head}; the tree has no labelled node");
        }
        format!("{head}; labels in the tree: {labels}")
    }
}

/// The failure message for a finder that matched `count` nodes.
fn ambiguous(find: &Finder, count: usize) -> String {
    let head = format!("{count} nodes with {}", find.describe());
    if find.wanted_role().is_some() {
        head
    } else {
        format!("{head}; give a role to pick one")
    }
}

/// The labels as `"a", "b"`, at most `MAX_LISTED_LABELS`, then how many more.
fn listed<'a>(labels: impl Iterator<Item = Option<&'a str>>) -> String {
    let labels: Vec<_> = labels.flatten().collect();
    let shown: Vec<_> = labels
        .iter()
        .take(MAX_LISTED_LABELS)
        .map(|l| format!("{l:?}"))
        .collect();
    let mut out = shown.join(", ");
    if labels.len() > MAX_LISTED_LABELS {
        out.push_str(&format!(", and {} more", labels.len() - MAX_LISTED_LABELS));
    }
    out
}
