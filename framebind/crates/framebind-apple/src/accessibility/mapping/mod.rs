// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! What UIKit's and AppKit's accessibility need from an AccessKit node, as plain values: the rule that makes
//! a node an element or a container, its traits, label, value and hint, its frame in points,
//! its extra actions, the element at a point, a scroll direction as an action, and the
//! notifications a tree change asks for. No UIKit or AppKit type is named here, so the Mac host's tests
//! run all of it on the gallery's real trees.
//!
//! Text leaves as `String`s. A masked secret reads as bullets in every property; a secret the
//! person has shown reads as its text, which the person asked to see.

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

/// The character a masked secret shows for each of its characters.
pub(super) const BULLET: char = '\u{2022}';

/// The label of `node`. A label node reads its text as its label.
pub(crate) fn label(node: &NodeRef) -> Option<String> {
    if node.label_comes_from_value() {
        node.value()
    } else {
        node.label()
    }
}

/// The hint of `node`: its description, which carries a field's error.
pub(crate) fn hint(node: &NodeRef) -> Option<String> {
    node.description()
}

/// The value of `node`: "1" or "0" for a toggle and "2" for a mixed one (a radio is no toggle:
/// its choice is the selected trait), then its text, then its number. A label node has none,
/// since its text is its label. A password input answers one bullet per character whatever its
/// value holds: the consumer masks a value of distinct characters itself, and leaves a value of
/// one repeated character as it is.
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

/// The on or off state UIKit shows as a toggle: none for a radio, whose state is a choice. UIKit
/// has no radio; a `UISegmentedControl` segment is a button with the selected trait.
pub(super) fn toggle_state(node: &NodeRef) -> Option<Toggled> {
    node.toggled().filter(|_| node.role() != Role::RadioButton)
}

/// The value of a toggle: the accessibility value of a checkbox on the Mac (0 off, 1 on,
/// 2 mixed; not `NSControl.StateValue`, whose mixed is -1), which WebKit's iOS wrapper also gives
/// a mixed checkbox. UIKit has no mixed state of its own.
pub(crate) fn toggle_value(toggled: Toggled) -> i64 {
    match toggled {
        Toggled::False => 0,
        Toggled::True => 1,
        Toggled::Mixed => 2,
    }
}

/// The action for UIKit's `accessibilityScroll:`, from its raw `UIAccessibilityScrollDirection`
/// (hostile input, so any other number is refused). UIKit names the direction the scroll bar
/// moves and the core the direction the content moves, so up asks for a scroll down and down
/// for a scroll up; left and next ask left, right and previous ask right.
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
