// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.

//! What a change of the tree asks the platform to be told: a layout change (with the element the
//! app moved its focus to, when the platform's focus is elsewhere), the elements that left, the
//! controls with a new value (AppKit only), and the texts to speak. The plan is made while the
//! consumer applies an update and is posted later, after every borrow is gone.

use std::fmt;

use accesskit::{Live, NodeId, Role};
use accesskit_consumer::{FilterResult, NodeRef, TreeChangeHandler, common_filter};

use super::filter::{ElementRule, is_announcement};
use super::label;

/// How an announcement is queued by the screen reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    /// A polite live region: spoken after what is being said.
    Low,
    /// An assertive live region.
    High,
}

/// A text to speak.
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

/// The layout notification a change asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LayoutChange {
    #[default]
    None,
    /// The layout changed: UIKit reads the screen again and keeps its focus.
    Layout,
    /// The layout changed and the app's focus is on this node, which UIKit's focus is not.
    Focus(NodeId),
}

/// The notifications for one tree update.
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

    /// Whether an element came, went or changed its place, which a focus move alone does not say.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn elements_moved(&self) -> bool {
        self.moved
    }

    /// The elements whose value changed, for a platform that is told of them
    /// ([`PlanBuilder::new`]).
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn values(&self) -> &[NodeId] {
        &self.values
    }

    pub(crate) fn announcements(&self) -> &[Announcement] {
        &self.announcements
    }

    /// The elements that left the tree, for the glue to drop.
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

/// Collects a [`NotificationPlan`] from the changes the consumer reports.
pub(crate) struct PlanBuilder {
    /// The element UIKit's own focus is on: the app's focus moving there needs no notice.
    platform_focus: Option<NodeId>,
    tells_values: bool,
    plan: NotificationPlan,
}

impl PlanBuilder {
    /// A builder for a platform whose own focus is on `platform_focus`, and which is told of a
    /// control's new value when `tells_values`: AppKit, whose screen reader says a switch's new
    /// state on that notification. UIKit has no such notification and reads the value again.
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

/// Whether the node's place in what UIKit reads changed. A value or label alone does not count:
/// a notification would interrupt the screen reader while it echoes typing. The children that
/// make a node a container count, except text runs, which change whenever a line wraps, and
/// announcement nodes, which come and go under the root with no element behind them: both are
/// skipped.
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

/// Whether a control's value is another: its on or off, its number, its text or whether it is the
/// chosen one. A text on the page is no control, and its change is not told: a person who reads
/// something else is not interrupted.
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
        // An announcement node is spoken but is no element: it moves nothing.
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
