// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.

//! The notifications for a change of the tree. The plan is made while the consumer applies the
//! update and is posted later, with no borrow held.

use std::fmt;

use accesskit::{Live, NodeId, Role};
use accesskit_consumer::{FilterResult, NodeRef, TreeChangeHandler, common_filter};

use super::filter::{ElementRule, is_announcement};
use super::label;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    /// Spoken after what is being said.
    Low,
    High,
}

pub(crate) struct Announcement {
    text: String,
    priority: Priority,
}

impl Announcement {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn priority(&self) -> Priority {
        self.priority
    }
}

impl fmt::Debug for Announcement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Announcement")
            .field("priority", &self.priority)
            .field("len", &self.text.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LayoutChange {
    #[default]
    None,
    /// UIKit reads the screen again and keeps its focus.
    Layout,
    /// The app's focus is on this node, and the platform's is not.
    Focus(NodeId),
}

#[derive(Default)]
pub(crate) struct NotificationPlan {
    layout: LayoutChange,
    moved: bool,
    announcements: Vec<Announcement>,
    removed: Vec<NodeId>,
    values: Vec<NodeId>,
}

impl NotificationPlan {
    pub(crate) fn layout_change(&self) -> LayoutChange {
        self.layout
    }

    /// Whether an element came, went or changed its place. A focus move alone does not count.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn elements_moved(&self) -> bool {
        self.moved
    }

    /// The elements with a new value, for a platform that is told of them.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn values(&self) -> &[NodeId] {
        &self.values
    }

    pub(crate) fn announcements(&self) -> &[Announcement] {
        &self.announcements
    }

    pub(crate) fn removed(&self) -> &[NodeId] {
        &self.removed
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.layout == LayoutChange::None
            && self.announcements.is_empty()
            && self.removed.is_empty()
            && self.values.is_empty()
    }
}

impl fmt::Debug for NotificationPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationPlan")
            .field("layout", &self.layout)
            .field("announcements", &self.announcements.len())
            .field("removed", &self.removed.len())
            .field("values", &self.values.len())
            .finish()
    }
}

pub(crate) struct PlanBuilder {
    platform_focus: Option<NodeId>,
    tells_values: bool,
    plan: NotificationPlan,
}

impl PlanBuilder {
    /// With `tells_values` the plan lists new values: VoiceOver on the Mac says a switch's new
    /// state on AppKit's notification for one. UIKit has no such notification and reads the value
    /// again.
    pub(crate) fn new(platform_focus: Option<NodeId>, tells_values: bool) -> PlanBuilder {
        PlanBuilder {
            platform_focus,
            tells_values,
            plan: NotificationPlan::default(),
        }
    }

    pub(crate) fn finish(self) -> NotificationPlan {
        self.plan
    }

    fn layout_changed(&mut self) {
        self.plan.moved = true;
        if self.plan.layout == LayoutChange::None {
            self.plan.layout = LayoutChange::Layout;
        }
    }

    fn focus_moved_to(&mut self, id: NodeId) {
        if self.platform_focus != Some(id) {
            self.plan.layout = LayoutChange::Focus(id);
        }
    }

    fn remove(&mut self, id: NodeId) {
        self.layout_changed();
        if self.platform_focus == Some(id) {
            self.platform_focus = None;
        }
        self.plan.removed.push(id);
    }

    fn remove_subtree(&mut self, root: &NodeRef) {
        let mut pending = vec![*root];
        while let Some(node) = pending.pop() {
            pending.extend(node.filtered_children(common_filter));
            if ElementRule::of(&node) != ElementRule::Hidden {
                self.remove(node.locate().0);
            }
        }
    }

    fn announce(&mut self, node: &NodeRef) {
        let Some(text) = label(node) else {
            return;
        };
        let priority = if node.live() == Live::Assertive {
            Priority::High
        } else {
            Priority::Low
        };
        self.plan
            .announcements
            .push(Announcement { text, priority });
    }
}

/// Whether the node's place in what the platform reads changed. A new value or label does not
/// count: the notification would interrupt the echo of typing. Text runs, which change when a line
/// wraps, and announcement nodes are no elements and do not count either.
fn layout_differs(old_node: &NodeRef, new_node: &NodeRef) -> bool {
    fn children<'a>(
        node: &NodeRef<'a>,
    ) -> impl Iterator<Item = accesskit_consumer::FullNodeId> + use<'a> {
        node.children()
            .filter(|child| child.role() != Role::TextRun && !is_announcement(child))
            .map(|child| child.id())
    }
    fn rule_differs(old: Option<NodeRef>, new: Option<NodeRef>) -> bool {
        old.map(|node| ElementRule::of(&node)) != new.map(|node| ElementRule::of(&node))
    }
    let (old, new) = (old_node.data(), new_node.data());
    rule_differs(Some(*old_node), Some(*new_node))
        || rule_differs(
            old_node.filtered_parent(&common_filter),
            new_node.filtered_parent(&common_filter),
        )
        || old_node.role() != new_node.role()
        || old.bounds() != new.bounds()
        || old.transform() != new.transform()
        || !children(old_node).eq(children(new_node))
}

/// Whether a control has a new value. A text on the page is no control: telling its change would
/// interrupt a person who reads something else.
fn value_differs(old_node: &NodeRef, new_node: &NodeRef) -> bool {
    let (old, new) = (old_node.data(), new_node.data());
    new_node.role() != Role::Label
        && (old.toggled() != new.toggled()
            || old.numeric_value() != new.numeric_value()
            || old.value() != new.value()
            || old.is_selected() != new.is_selected())
}

impl TreeChangeHandler for PlanBuilder {
    fn node_added(&mut self, node: &NodeRef) {
        if common_filter(node) != FilterResult::Include {
            return;
        }
        // An announcement node is spoken but is no element.
        if ElementRule::of(node) != ElementRule::Hidden {
            self.layout_changed();
        }
        if node.live() != Live::Off {
            self.announce(node);
        }
    }

    fn node_updated(&mut self, old_node: &NodeRef, new_node: &NodeRef) {
        let old_result = common_filter(old_node);
        let new_result = common_filter(new_node);
        let (old_included, new_included) = (
            old_result == FilterResult::Include,
            new_result == FilterResult::Include,
        );
        if old_included && !new_included {
            if new_result == FilterResult::ExcludeSubtree {
                self.remove_subtree(old_node);
            } else if ElementRule::of(old_node) != ElementRule::Hidden {
                self.remove(new_node.locate().0);
            }
            return;
        }
        let was_filtered_out = !old_included;
        let is_element = ElementRule::of(new_node) != ElementRule::Hidden;
        if new_included && is_element && (was_filtered_out || layout_differs(old_node, new_node)) {
            self.layout_changed();
        }
        if self.tells_values && is_element && !was_filtered_out && value_differs(old_node, new_node)
        {
            self.plan.values.push(new_node.locate().0);
        }
        if new_included
            && new_node.live() != Live::Off
            && (was_filtered_out
                || new_node.live() != old_node.live()
                || label(new_node) != label(old_node))
        {
            self.announce(new_node);
        }
    }

    fn focus_moved(&mut self, _old_node: Option<&NodeRef>, new_node: Option<&NodeRef>) {
        let Some(new_node) = new_node else {
            return;
        };
        if common_filter(new_node) == FilterResult::Include {
            self.focus_moved_to(new_node.locate().0);
        }
    }

    fn node_removed(&mut self, node: &NodeRef) {
        if common_filter(node) == FilterResult::Include
            && ElementRule::of(node) != ElementRule::Hidden
        {
            self.remove(node.locate().0);
        }
    }
}
