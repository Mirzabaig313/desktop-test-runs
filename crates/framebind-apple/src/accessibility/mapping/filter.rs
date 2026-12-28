// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! Which nodes are elements, which are containers, and what lies in them.
//!
//! UIKit ignores the children of an element. So a node with things inside that a person must reach
//! is a container, and any other is a leaf whose descendants only add to its label.

use std::iter::successors;

use accesskit::{Action, Live, NodeId, Point, Role};
use accesskit_consumer::{FilterResult, NodeRef, common_filter};
use framebind_core::EXTRA_ACTION_CLASS;

use super::label;

/// The actions that are no scroll. The focus comes first, so that the others can be asked for
/// alone.
const NON_SCROLL_ACTIONS: [Action; 10] = [
    Action::Focus,
    Action::Click,
    Action::Increment,
    Action::Decrement,
    Action::Expand,
    Action::Collapse,
    Action::CustomAction,
    Action::ReplaceSelectedText,
    Action::SetTextSelection,
    Action::SetValue,
];

/// What becomes of the controls inside a leaf, such as a password field's eye.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NestedControls {
    /// They are custom actions of the leaf, since UIKit shows nothing inside an element.
    #[cfg_attr(
        not(any(test, target_os = "ios")),
        expect(dead_code, reason = "UIKit's answer")
    )]
    Folded,
    /// They are elements after the leaf, as in AppKit's own fields. The keyboard focus goes to
    /// each, and a screen reader follows it there.
    Listed,
}

/// What a node is to UIKit. To AppKit a container is an element too, a group or a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementRule {
    /// An element, read as one thing.
    Leaf,
    /// Holds elements and is none itself.
    Container,
    /// Filtered out, an announcement node, or an extra action that another element offers.
    Hidden,
}

impl ElementRule {
    /// A node with a value, a toggled state or an action other than a scroll or the focus is a
    /// leaf. A node with only the focus is a leaf when it has no children: a scroll stop holds the
    /// text and controls inside it. Any other node is a container when something below it can be
    /// reached.
    pub(crate) fn of(node: &NodeRef) -> ElementRule {
        if common_filter(node) != FilterResult::Include || is_announcement(node) {
            return ElementRule::Hidden;
        }
        if is_extra_action(node) && offered_by(node).is_some() {
            return ElementRule::Hidden;
        }
        if has_non_scroll_non_focus_action(node)
            || node.toggled().is_some()
            || node.has_value()
            || node.numeric_value().is_some()
        {
            return ElementRule::Leaf;
        }
        if node.supports_action(Action::Focus, &common_filter) {
            return if node.filtered_children(common_filter).next().is_some() {
                ElementRule::Container
            } else {
                ElementRule::Leaf
            };
        }
        if has_focusable_child_or_any_grandchild(node) {
            ElementRule::Container
        } else {
            ElementRule::Leaf
        }
    }
}

/// A node the core adds so that a text is spoken: live, touch-transparent and with no size. It is
/// never listed.
pub(super) fn is_announcement(node: &NodeRef) -> bool {
    node.live() != Live::Off
        && node.is_touch_transparent()
        && node.raw_bounds().is_some_and(|bounds| bounds.is_empty())
}

/// The button the core makes for an extra action (`BuildCx::accessibility_action`). It covers its
/// owner's whole box and is not drawn.
fn is_extra_action(node: &NodeRef) -> bool {
    node.class_name() == Some(EXTRA_ACTION_CLASS)
}

/// The element that offers `action` in its owner's place: the owner's one other child, when that is
/// a leaf. The row inside a swipe row is one. Without it the action stays an element.
fn offered_by<'a>(action: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    let owner = action.parent()?;
    let mut others = owner
        .filtered_children(common_filter)
        .filter(|child| !is_extra_action(child));
    let only = others.next()?;
    (others.next().is_none() && ElementRule::of(&only) == ElementRule::Leaf).then_some(only)
}

/// Whether `node` is a control of its own inside a leaf.
fn is_nested_control(node: &NodeRef) -> bool {
    !is_extra_action(node)
        && ElementRule::of(node) == ElementRule::Leaf
        && has_non_scroll_non_focus_action(node)
        && strict_outermost_leaf(node).is_some()
}

fn outermost_leaf<'a>(node: NodeRef<'a>) -> Option<NodeRef<'a>> {
    successors(Some(node), |node| node.filtered_parent(&common_filter))
        .filter(|node| ElementRule::of(node) == ElementRule::Leaf)
        .last()
}

/// The outermost leaf around `node`. The root does not count: it is the view.
fn strict_outermost_leaf<'a>(node: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    outermost_leaf(node.filtered_parent(&common_filter)?).filter(|leaf| !leaf.is_root())
}

fn supports_any_action(node: &NodeRef, actions: &[Action]) -> bool {
    let data = node.data();
    if actions.iter().any(|&action| data.supports_action(action)) {
        return true;
    }
    node.filtered_parent(&common_filter).is_some_and(|parent| {
        let parent = parent.data();
        actions
            .iter()
            .any(|&action| parent.child_supports_action(action))
    })
}

fn has_non_scroll_action(node: &NodeRef) -> bool {
    supports_any_action(node, &NON_SCROLL_ACTIONS)
}

fn has_non_scroll_non_focus_action(node: &NodeRef) -> bool {
    supports_any_action(node, &NON_SCROLL_ACTIONS[1..])
}

fn can_be_focused(node: &NodeRef) -> bool {
    node.has_label()
        || node.toggled().is_some()
        || node.has_value()
        || node.numeric_value().is_some()
        || node.has_description()
        || has_non_scroll_action(node)
}

fn has_focusable_child_or_any_grandchild(node: &NodeRef) -> bool {
    node.filtered_children(common_filter).any(|child| {
        can_be_focused(&child) || child.filtered_children(common_filter).next().is_some()
    })
}

/// The elements UIKit lists inside `node`. The root lists its elements whatever its rule is.
pub(crate) fn element_children<'a>(
    node: &NodeRef<'a>,
) -> impl Iterator<Item = NodeRef<'a>> + use<'a> {
    let lists = node.is_root() || ElementRule::of(node) == ElementRule::Container;
    node.filtered_children(common_filter)
        .filter(move |child| lists && ElementRule::of(child) != ElementRule::Hidden)
}

/// Whether AppKit would show `node` as a group with nothing to say, such as the box of a swipe row.
/// Its elements are listed in its place. A modal group stays, since it marks what is behind it.
fn is_seen_through(node: &NodeRef) -> bool {
    matches!(node.role(), Role::ListItem | Role::Group)
        && ElementRule::of(node) == ElementRule::Container
        && !node.has_label()
        && !node.supports_action(Action::Focus, &common_filter)
        && !node.is_modal()
}

/// The elements inside `node` with [`NestedControls::Listed`]: each leaf is followed by the
/// controls inside it, and a nameless group is replaced by its elements.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn listed_children<'a>(node: &NodeRef<'a>) -> Vec<NodeRef<'a>> {
    let mut listed = Vec::new();
    let mut waiting: Vec<_> = element_children(node).collect();
    waiting.reverse();
    while let Some(child) = waiting.pop() {
        if is_seen_through(&child) {
            let from = waiting.len();
            waiting.extend(element_children(&child));
            waiting[from..].reverse();
            continue;
        }
        listed.push(child);
        if ElementRule::of(&child) == ElementRule::Leaf {
            listed.extend(nested_controls(&child));
        }
    }
    listed
}

#[cfg(any(test, target_os = "macos"))]
fn nested_controls<'a>(leaf: &NodeRef<'a>) -> Vec<NodeRef<'a>> {
    let mut controls = Vec::new();
    let mut waiting: Vec<_> = leaf.filtered_children(common_filter).rev().collect();
    while let Some(node) = waiting.pop() {
        waiting.extend(node.filtered_children(common_filter).rev());
        if is_nested_control(&node) {
            controls.push(node);
        }
    }
    controls
}

/// The element that holds `node`, or `None` for the view. With [`NestedControls::Listed`] it is the
/// one that [`listed_children`] lists it in.
pub(crate) fn holder<'a>(node: &NodeRef<'a>, nested: NestedControls) -> Option<NodeRef<'a>> {
    let listed = nested == NestedControls::Listed;
    let leaf = (listed && is_nested_control(node))
        .then(|| strict_outermost_leaf(node))
        .flatten();
    let first = leaf
        .as_ref()
        .unwrap_or(node)
        .filtered_parent(&common_filter);
    successors(first, |parent| parent.filtered_parent(&common_filter))
        .find(|parent| !(listed && is_seen_through(parent)))
        .filter(|parent| !parent.is_root())
}

/// The custom actions of a leaf with [`NestedControls::Listed`], where nested controls are
/// elements.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn extra_actions<'a>(
    node: &NodeRef<'a>,
) -> impl Iterator<Item = (NodeId, String)> + use<'a> {
    let tree = node.tree_state;
    custom_actions(node).filter(move |(id, _)| {
        tree.node_by_tree_local_id(*id, accesskit::TreeId::ROOT)
            .is_some_and(|action| is_extra_action(&action))
    })
}

/// The custom actions of a leaf with their labels: the buttons inside it, then the extra actions of
/// the owner it speaks for ([`offered_by`]). A container has none.
pub(crate) fn custom_actions<'a>(
    node: &NodeRef<'a>,
) -> impl Iterator<Item = (NodeId, String)> + use<'a> {
    let mut stack = Vec::new();
    if ElementRule::of(node) == ElementRule::Leaf {
        if let Some(owner) = owner_spoken_for(node) {
            stack.extend(owner.children().rev().filter(is_extra_action));
        }
        stack.extend(node.filtered_children(common_filter).rev());
    }
    ExtraActions { stack }
}

/// The owner whose extra actions `node` offers: the nearest parent that has any, up to the first
/// parent that is included in the tree.
fn owner_spoken_for<'a>(node: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    let mut parent = node.parent();
    while let Some(owner) = parent {
        if let Some(action) = owner.children().find(is_extra_action) {
            return offered_by(&action)
                .is_some_and(|offers| offers.id() == node.id())
                .then_some(owner);
        }
        if common_filter(&owner) == FilterResult::Include {
            return None;
        }
        parent = owner.parent();
    }
    None
}

struct ExtraActions<'a> {
    stack: Vec<NodeRef<'a>>,
}

impl Iterator for ExtraActions<'_> {
    type Item = (NodeId, String);

    fn next(&mut self) -> Option<(NodeId, String)> {
        while let Some(node) = self.stack.pop() {
            self.stack
                .extend(node.filtered_children(common_filter).rev());
            let is_extra_action =
                node.role() == Role::Button && node.data().supports_action(Action::Click);
            if let Some(name) = is_extra_action.then(|| label(&node)).flatten() {
                return Some((node.locate().0, name));
            }
        }
        None
    }
}

/// Whether `node` is a dialog or a sheet over the page, which keeps the screen reader inside it.
pub(crate) fn is_modal_group(node: &NodeRef) -> bool {
    node.is_modal()
}

/// The element that reads `node` out: the listed control or the outermost leaf it is or lies in.
/// `None` for a container and what lies in no leaf.
pub(crate) fn read_as<'a>(node: &NodeRef<'a>, nested: NestedControls) -> Option<NodeRef<'a>> {
    if nested == NestedControls::Listed {
        let control = successors(Some(*node), |node| node.filtered_parent(&common_filter))
            .find(is_nested_control);
        if control.is_some() {
            return control;
        }
    }
    outermost_leaf(*node)
}

/// The element with the keyboard focus while the app's focus is on `node`. With
/// [`NestedControls::Listed`] it can be a container. The root stands for the view.
pub(crate) fn focus_reader<'a>(node: &NodeRef<'a>, nested: NestedControls) -> Option<NodeRef<'a>> {
    read_as(node, nested)
        .or_else(|| (nested == NestedControls::Listed && !is_seen_through(node)).then_some(*node))
        .filter(|reader| reader.is_root() || ElementRule::of(reader) != ElementRule::Hidden)
}

/// The element at `point_px`, in the root's pixels: what reads out the deepest node there. A
/// container is no answer, and neither is an extra action, which covers its owner's whole box.
pub(crate) fn node_at<'a>(
    root: NodeRef<'a>,
    point_px: Point,
    nested: NestedControls,
) -> Option<NodeRef<'a>> {
    if !(point_px.x.is_finite() && point_px.y.is_finite()) {
        return None;
    }
    let point = root.transform().inverse() * point_px;
    let filter = |node: &NodeRef| {
        if is_extra_action(node) {
            FilterResult::ExcludeSubtree
        } else {
            common_filter(node)
        }
    };
    read_as(&root.node_at_point(point, &filter).unwrap_or(root), nested)
}
