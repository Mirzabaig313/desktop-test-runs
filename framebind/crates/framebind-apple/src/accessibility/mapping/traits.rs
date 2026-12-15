// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! What UIKit calls an element's traits and its container type, read from a node. The bits are
//! this crate's own; the element classes turn each into UIKit's constant.

use std::fmt;
use std::ops::{BitOr, BitOrAssign};

use accesskit::{Live, Role, Toggled};
use accesskit_consumer::{NodeRef, common_filter};

use super::filter::is_modal_group;

/// A set of accessibility traits, as bits of this crate's own.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TraitSet(u16);

impl TraitSet {
    pub(crate) const NONE: TraitSet = TraitSet(0);
    pub(crate) const BUTTON: TraitSet = TraitSet(1 << 0);
    pub(crate) const LINK: TraitSet = TraitSet(1 << 1);
    pub(crate) const IMAGE: TraitSet = TraitSet(1 << 2);
    pub(crate) const STATIC_TEXT: TraitSet = TraitSet(1 << 3);
    pub(crate) const HEADER: TraitSet = TraitSet(1 << 4);
    pub(crate) const ADJUSTABLE: TraitSet = TraitSet(1 << 5);
    pub(crate) const SEARCH_FIELD: TraitSet = TraitSet(1 << 6);
    pub(crate) const NOT_ENABLED: TraitSet = TraitSet(1 << 7);
    pub(crate) const SELECTED: TraitSet = TraitSet(1 << 8);
    /// The toggle trait, which UIKit has from iOS 17.
    pub(crate) const TOGGLE: TraitSet = TraitSet(1 << 9);
    pub(crate) const UPDATES_FREQUENTLY: TraitSet = TraitSet(1 << 10);
    pub(crate) const ALLOWS_DIRECT_INTERACTION: TraitSet = TraitSet(1 << 11);

    /// The bits, for the element class to map one by one.
    pub(crate) const fn bits(self) -> u16 {
        self.0
    }

    /// Whether every trait of `other` is in this set.
    pub(crate) const fn contains(self, other: TraitSet) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for TraitSet {
    type Output = TraitSet;

    fn bitor(self, other: TraitSet) -> TraitSet {
        TraitSet(self.0 | other.0)
    }
}

impl BitOrAssign for TraitSet {
    fn bitor_assign(&mut self, other: TraitSet) {
        self.0 |= other.0;
    }
}

impl fmt::Debug for TraitSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TraitSet({:#014b})", self.bits())
    }
}

/// The on or off state UIKit shows as a toggle: none for a radio, whose state is a choice. UIKit
/// has no radio; a `UISegmentedControl` segment is a button with the selected trait.
pub(super) fn toggle_state(node: &NodeRef) -> Option<Toggled> {
    node.toggled().filter(|_| node.role() != Role::RadioButton)
}

/// Whether `node` is the chosen radio of its group, which UIKit marks as selected.
fn is_chosen_radio(node: &NodeRef) -> bool {
    node.role() == Role::RadioButton && node.toggled() == Some(Toggled::True)
}

/// The traits of `node`: its role's, then its state's. A list item that answers a click (a row
/// that opens a page or picks an item) is a button as well: `accessibilityActivate` clicks it,
/// and VoiceOver says "button" for what activates. `accesskit_ios` 0.3.0 gives a list item no
/// trait whatever it answers; this is the one place the two differ.
pub(crate) fn traits(node: &NodeRef) -> TraitSet {
    let mut set = match node.role() {
        Role::Button
        | Role::DefaultButton
        | Role::DisclosureTriangle
        | Role::CheckBox
        | Role::RadioButton
        | Role::Switch
        | Role::MenuItemCheckBox
        | Role::MenuItemRadio
        | Role::Tab => TraitSet::BUTTON,
        Role::Link => TraitSet::LINK,
        Role::Image => TraitSet::IMAGE,
        Role::Label => TraitSet::STATIC_TEXT,
        Role::Heading => TraitSet::HEADER,
        Role::Slider | Role::SpinButton => TraitSet::ADJUSTABLE,
        Role::SearchInput => TraitSet::SEARCH_FIELD,
        _ => TraitSet::NONE,
    };
    if node.role() == Role::ListItem && node.is_clickable(&common_filter) {
        set |= TraitSet::BUTTON;
    }
    if node.is_disabled() {
        set |= TraitSet::NOT_ENABLED;
    }
    if toggle_state(node).is_some() {
        set |= TraitSet::TOGGLE;
    }
    if node.is_selected() == Some(true) || is_chosen_radio(node) {
        set |= TraitSet::SELECTED;
    }
    if node.role() == Role::ProgressIndicator || node.live() != Live::Off {
        set |= TraitSet::UPDATES_FREQUENTLY;
    }
    if node.is_touch_transparent() {
        set |= TraitSet::ALLOWS_DIRECT_INTERACTION;
    }
    set
}

/// UIKit's container types, for the elements that group others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContainerKind {
    None,
    List,
    DataTable,
    Landmark,
    SemanticGroup,
}

/// The container type of `node`. A modal group is a semantic group, so UIKit reads its label
/// as the group's name.
pub(crate) fn container_kind(node: &NodeRef) -> ContainerKind {
    if is_modal_group(node) {
        return ContainerKind::SemanticGroup;
    }
    match node.role() {
        Role::Table | Role::Grid | Role::TreeGrid | Role::ListGrid => ContainerKind::DataTable,
        Role::List | Role::ListBox | Role::DescriptionList | Role::Tree => ContainerKind::List,
        Role::Article
        | Role::Banner
        | Role::Complementary
        | Role::ContentInfo
        | Role::Footer
        | Role::Form
        | Role::Main
        | Role::Navigation
        | Role::Region
        | Role::Search => ContainerKind::Landmark,
        Role::Group => ContainerKind::SemanticGroup,
        _ => ContainerKind::None,
    }
}
