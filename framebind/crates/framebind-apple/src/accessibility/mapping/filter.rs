// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! Which nodes are elements and which are containers, the elements inside a container, the
//! extra actions of a leaf, and the element at a point.
//!
//! UIKit ignores the children of an element, so a node that holds things a person must reach is
//! a container, and a node that is read as one thing is a leaf whose descendants only add to its
//! label.

use std::iter::successors;

use accesskit::{Action, Live, NodeId, Point, Role};
use accesskit_consumer::{FilterResult, NodeRef, common_filter};
use framebind_core::EXTRA_ACTION_CLASS;

use super::label;

/// The actions that are neither a scroll nor the focus. The focus comes first, so the others can
/// be asked for on their own.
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

/// What a node is to UIKit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementRule {
    /// An accessibility element, read as one thing; its descendants only add to its label.
    Leaf,
    /// Not an element itself: it holds elements.
    Container,
    /// Not in the tree UIKit sees: filtered out, an announcement node, or an extra action that
    /// another element offers.
    Hidden,
}

impl ElementRule {
    /// The rule for `node`.
    ///
    /// A node with a value, a toggled state or an action other than a scroll or the focus is a
    /// leaf. A node with the focus and nothing else is a leaf only while it has no children: a
    /// scroll stop holds the text and the controls inside it, so with children it is a container.
    /// Any other node is a container when something below it can be reached.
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

/// A node the core adds so an assistive technology speaks a text: live, touch-transparent, and
/// with no size. It is announced when it appears and is never listed.
pub(super) fn is_announcement(node: &NodeRef) -> bool {
    node.live() != Live::Off
        && node.is_touch_transparent()
        && node.raw_bounds().is_some_and(|bounds| bounds.is_empty())
}

/// The button the core makes for an extra action (`BuildCx::accessibility_action`), over its
/// owner's whole box and drawn nowhere.
fn is_extra_action(node: &NodeRef) -> bool {
    node.class_name() == Some(EXTRA_ACTION_CLASS)
}

/// The element that offers the extra action `action` in its owner's place: the one other child of
/// the owner, when that is a leaf. A swipe row is such an owner: it is no element, and the row
/// inside it is. With no other child or several, or with a container, there is none, and the
/// action stays an element.
fn offered_by<'a>(action: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    let owner = action.parent()?;
    let mut others = owner
        .filtered_children(common_filter)
        .filter(|child| !is_extra_action(child));
    let only = others.next()?;
    (others.next().is_none() && ElementRule::of(&only) == ElementRule::Leaf).then_some(only)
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

/// The elements UIKit lists inside `node`: its filtered children that are not hidden, in tree
/// order. A leaf lists none. The root is the view and lists its elements whatever its rule says.
pub(crate) fn element_children<'a>(
    node: &NodeRef<'a>,
) -> impl Iterator<Item = NodeRef<'a>> + use<'a> {
    let lists = node.is_root() || ElementRule::of(node) == ElementRule::Container;
    node.filtered_children(common_filter)
        .filter(move |child| lists && ElementRule::of(child) != ElementRule::Hidden)
}

/// The extra actions of a leaf, with each one's label: its descendant buttons that can be clicked,
/// in tree order, then those of an owner it speaks for ([`offered_by`]). A container has none.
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

/// The owner whose extra actions `node` offers, if there is one: the nearest of its parents that
/// has extra actions, no further up than the first one that is a node of its own.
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

/// Whether `node` is a modal group: a dialog or a sheet the core shows over the page, which
/// holds the assistive technology inside it.
pub(crate) fn is_modal_group(node: &NodeRef) -> bool {
    node.is_modal()
}

/// The element at `point_px`, in the root's pixels, if there is one: the outermost leaf that
/// holds the deepest node at the point. An extra action lies over its owner's whole box, so it is
/// never an answer: a hit on a swipe row finds the row. A container is no answer. A point that is
/// not a number finds nothing.
pub(crate) fn node_at<'a>(root: NodeRef<'a>, point_px: Point) -> Option<NodeRef<'a>> {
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
    let hit = root.node_at_point(point, &filter).unwrap_or(root);
    successors(Some(hit), |node| node.filtered_parent(&common_filter))
        .filter(|node| ElementRule::of(node) == ElementRule::Leaf)
        .last()
}
