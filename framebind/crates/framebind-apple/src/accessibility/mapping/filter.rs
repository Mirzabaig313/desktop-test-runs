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

/// What becomes of the controls inside a leaf, such as a password field's eye. A platform has
/// one answer for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NestedControls {
    /// They are custom actions of the leaf: UIKit shows nothing inside an element.
    #[cfg_attr(
        not(any(test, target_os = "ios")),
        expect(dead_code, reason = "UIKit's answer")
    )]
    Folded,
    /// They are elements, listed right after the leaf, as AppKit's own fields have them: the
    /// keyboard focus goes to each, and a screen reader follows it there.
    Listed,
}

/// What a node is to UIKit. AppKit takes the same rule, with a container as an element that holds
/// others (a group, a list).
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

/// Whether `node` is a control of its own inside a leaf: something acts on it, and it is no extra
/// action.
fn is_nested_control(node: &NodeRef) -> bool {
    !is_extra_action(node)
        && ElementRule::of(node) == ElementRule::Leaf
        && has_non_scroll_non_focus_action(node)
        && strict_outermost_leaf(node).is_some()
}

/// The outermost leaf among `node` and its filtered ancestors.
fn outermost_leaf<'a>(node: NodeRef<'a>) -> Option<NodeRef<'a>> {
    successors(Some(node), |node| node.filtered_parent(&common_filter))
        .filter(|node| ElementRule::of(node) == ElementRule::Leaf)
        .last()
}

/// The outermost leaf `node` lies in, itself not counted. The root is the view, not a leaf that
/// others lie in.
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

/// The elements UIKit lists inside `node`: its filtered children that are not hidden, in tree
/// order. A leaf lists none. The root is the view and lists its elements whatever its rule says.
pub(crate) fn element_children<'a>(
    node: &NodeRef<'a>,
) -> impl Iterator<Item = NodeRef<'a>> + use<'a> {
    let lists = node.is_root() || ElementRule::of(node) == ElementRule::Container;
    node.filtered_children(common_filter)
        .filter(move |child| lists && ElementRule::of(child) != ElementRule::Hidden)
}

/// Whether `node` is a container that AppKit would show as a group with nothing to say: a row or a
/// group with no name that takes no focus, such as the box of a swipe row. Its elements are
/// listed in its place. A modal one is never seen through: it is what marks the rest as behind it.
fn is_seen_through(node: &NodeRef) -> bool {
    matches!(node.role(), Role::ListItem | Role::Group)
        && ElementRule::of(node) == ElementRule::Container
        && !node.has_label()
        && !node.supports_action(Action::Focus, &common_filter)
        && !node.is_modal()
}

/// The elements inside `node` where nested controls are [`NestedControls::Listed`]: its
/// [`element_children`], in tree order, each leaf followed by the controls inside it, and the
/// elements of a nameless row or group in its place.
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

/// The controls inside `leaf`, in tree order.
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

/// The element that holds `node`, or `None` for the view: its nearest filtered parent. Where
/// nested controls are [`NestedControls::Listed`], it is the one [`listed_children`] lists it in.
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

/// The custom actions left to a leaf where nested controls are [`NestedControls::Listed`]: the
/// extra actions alone.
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

/// The element that reads `node` out: the outermost leaf it lies in, or a listed control itself
/// or the one `node` lies in. `None` for a container and what lies in no leaf.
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

/// The element the keyboard focus is on while the app's is on `node`: what reads it out, or where
/// a container is an element (with [`NestedControls::Listed`]) the node itself. The root stands for
/// the view.
pub(crate) fn focus_reader<'a>(node: &NodeRef<'a>, nested: NestedControls) -> Option<NodeRef<'a>> {
    read_as(node, nested)
        .or_else(|| (nested == NestedControls::Listed && !is_seen_through(node)).then_some(*node))
        .filter(|reader| reader.is_root() || ElementRule::of(reader) != ElementRule::Hidden)
}

/// The element at `point_px`, in the root's pixels, if there is one: what reads the deepest node
/// at the point out ([`read_as`]). An extra action lies over its owner's whole box, so it is
/// never an answer: a hit on a swipe row finds the row. A container is no answer. A point that is
/// not a number finds nothing.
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
