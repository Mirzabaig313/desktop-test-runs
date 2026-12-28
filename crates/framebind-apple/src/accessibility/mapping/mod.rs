// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! What UIKit and AppKit ask of a node, as plain values that name neither: which nodes are
//! elements, their labels, values, frames, traits and actions, the element at a point, and the
//! notifications for a tree change.
//!
//! A masked secret reads as bullets in every property. A secret that the user chose to show reads
//! as its text.

mod events;
mod filter;
mod frames;
#[cfg(any(test, target_os = "ios"))]
mod traits;

#[cfg(test)]
mod tests;

#[cfg(any(test, target_os = "ios"))]
use accesskit::Action;
use accesskit::{Role, Toggled};
use accesskit_consumer::NodeRef;

pub(crate) use events::{LayoutChange, NotificationPlan, PlanBuilder, Priority};
#[cfg(any(test, target_os = "ios"))]
pub(crate) use filter::element_children;
#[cfg(test)]
pub(crate) use filter::read_as;
pub(crate) use filter::{
    ElementRule, NestedControls, custom_actions, focus_reader, holder, is_modal_group, node_at,
};
#[cfg(any(test, target_os = "macos"))]
pub(crate) use filter::{extra_actions, listed_children};
#[cfg(test)]
pub(crate) use frames::screen_rect;
pub(crate) use frames::{Frame, frame};
#[cfg(any(test, target_os = "ios"))]
pub(crate) use traits::{ContainerKind, TraitSet, container_kind, traits};

pub(super) const BULLET: char = '\u{2022}';

/// A label node reads its text as its label.
pub(crate) fn label(node: &NodeRef) -> Option<String> {
    if node.label_comes_from_value() {
        node.value()
    } else {
        node.label()
    }
}

/// The description, which carries a field's error.
pub(crate) fn hint(node: &NodeRef) -> Option<String> {
    node.description()
}

/// "1", "0" or "2" (mixed) for a toggle, else the text, else the number. A label node has none,
/// since its text is its label. A password input gets a bullet for each character here too: the
/// consumer's own mask leaves out a value of one repeated character.
pub(crate) fn value(node: &NodeRef) -> Option<String> {
    if let Some(toggled) = toggle_state(node) {
        return Some(toggle_value(toggled).to_string());
    }
    if node.label_comes_from_value() {
        return None;
    }
    if let Some(text) = node.value() {
        return Some(if node.is_password_input() {
            text.chars().map(|_| BULLET).collect()
        } else {
            text
        });
    }
    node.numeric_value().map(|number| number.to_string())
}

/// The on or off state. None for a radio button, which UIKit does not have: a chosen segment of a
/// `UISegmentedControl` is a button with the selected trait.
pub(super) fn toggle_state(node: &NodeRef) -> Option<Toggled> {
    node.toggled().filter(|_| node.role() != Role::RadioButton)
}

/// The accessibility value of a checkbox on the Mac, where mixed is 2 (`NSControl.StateValue` has
/// -1). UIKit has no mixed state.
pub(crate) fn toggle_value(toggled: Toggled) -> i64 {
    match toggled {
        Toggled::False => 0,
        Toggled::True => 1,
        Toggled::Mixed => 2,
    }
}

/// The action for UIKit's `accessibilityScroll:`, from its raw `UIAccessibilityScrollDirection`.
/// UIKit names the direction the scroll bar moves and the core the direction the content moves, so
/// the two are opposite.
#[cfg(any(test, target_os = "ios"))]
pub(crate) fn scroll_action(direction: isize) -> Option<Action> {
    match direction {
        1 | 6 => Some(Action::ScrollRight),
        2 | 5 => Some(Action::ScrollLeft),
        3 => Some(Action::ScrollDown),
        4 => Some(Action::ScrollUp),
        _ => None,
    }
}
