//! What of the element classes runs off the main thread, on the Catalyst target: the classes'
//! registration against UIKit's own method signatures, the trait and container-type constants, and
//! the run-time symbol lookups.
//!
//! A harness test runs on a thread of its own, not the main thread, so no element is made here:
//! an element method answers nothing off the main thread. What a made element answers is the
//! Catalyst element test's, on the main thread. The way to the node is `lookup`'s.

use framebind_host::testing::heap;
use objc2::runtime::AnyClass;
use objc2::{ClassType, sel};
use objc2_ui_kit::{
    UIAccessibilityContainerType, UIAccessibilityCustomAction, UIAccessibilityElement,
    UIAccessibilityTraitAdjustable, UIAccessibilityTraitAllowsDirectInteraction,
    UIAccessibilityTraitButton, UIAccessibilityTraitHeader, UIAccessibilityTraitImage,
    UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText,
    UIAccessibilityTraitUpdatesFrequently,
};

use super::actions::CustomAction;
use super::element::{Element, ElementIvars, container_type, uikit_traits};
use super::symbols;
use crate::accessibility::mapping::{ContainerKind, TraitSet};

/// Every UIKit trait constant `uikit_traits` maps, read from UIKit.
fn constants() -> [(TraitSet, u64); 11] {
    // SAFETY: each is a UIKit `const` global of type `UIAccessibilityTraits` that every iOS
    // version this crate runs on defines (iOS 6 or earlier); reading one copies a `u64`.
    unsafe {
        [
            (TraitSet::BUTTON, UIAccessibilityTraitButton),
            (TraitSet::LINK, UIAccessibilityTraitLink),
            (TraitSet::IMAGE, UIAccessibilityTraitImage),
            (TraitSet::STATIC_TEXT, UIAccessibilityTraitStaticText),
            (TraitSet::HEADER, UIAccessibilityTraitHeader),
            (TraitSet::ADJUSTABLE, UIAccessibilityTraitAdjustable),
            (TraitSet::SEARCH_FIELD, UIAccessibilityTraitSearchField),
            (TraitSet::NOT_ENABLED, UIAccessibilityTraitNotEnabled),
            (TraitSet::SELECTED, UIAccessibilityTraitSelected),
            (
                TraitSet::UPDATES_FREQUENTLY,
                UIAccessibilityTraitUpdatesFrequently,
            ),
            (
                TraitSet::ALLOWS_DIRECT_INTERACTION,
                UIAccessibilityTraitAllowsDirectInteraction,
            ),
        ]
    }
}

/// Registration checks each overridden method against the superclass's signature in a debug
/// build, and panics on a mismatch.
#[test]
fn the_classes_register_with_uikits_signatures() {
    let element: &AnyClass = Element::class();
    assert_eq!(element.superclass(), Some(UIAccessibilityElement::class()));
    // The class's own methods only: `instance_method` would also find the superclass's.
    let own: Vec<_> = element
        .instance_methods()
        .iter()
        .map(|m| m.name())
        .collect();
    for selector in [
        sel!(accessibilityContainer),
        sel!(setAccessibilityContainer:),
        sel!(isAccessibilityElement),
        sel!(accessibilityLabel),
        sel!(accessibilityValue),
        sel!(accessibilityHint),
        sel!(accessibilityTraits),
        sel!(accessibilityFrame),
        sel!(accessibilityElements),
        sel!(accessibilityContainerType),
        sel!(accessibilityViewIsModal),
        sel!(accessibilityCustomActions),
        sel!(isSecureTextEntry),
        sel!(accessibilityActivate),
        sel!(accessibilityIncrement),
        sel!(accessibilityDecrement),
        sel!(accessibilityScroll:),
        sel!(performCustomAction:),
        sel!(accessibilityElementDidBecomeFocused),
        sel!(accessibilityElementDidLoseFocus),
    ] {
        assert!(own.contains(&selector), "the element defines {selector:?}");
    }
    assert!(
        std::mem::needs_drop::<Element>(),
        "the element's Drop releases its lookup"
    );
    let action: &AnyClass = CustomAction::class();
    assert_eq!(
        action.superclass(),
        Some(UIAccessibilityCustomAction::class())
    );
}

#[test]
fn each_trait_maps_to_its_uikit_constant() {
    for (bit, constant) in constants() {
        assert_eq!(uikit_traits(bit), constant, "{bit:?}");
    }
    let all = constants()
        .iter()
        .fold(TraitSet::NONE, |set, (bit, _)| set | *bit);
    let expected = constants()
        .iter()
        .fold(0, |sum, (_, constant)| sum | constant);
    assert_eq!(uikit_traits(all), expected, "every bit at once");
    assert_eq!(uikit_traits(TraitSet::NONE), 0);
    assert_eq!(
        uikit_traits(TraitSet::TOGGLE),
        symbols::toggle_trait(),
        "the toggle trait is the looked-up one"
    );
    let ops = heap::ops_here(|| {
        uikit_traits(all | TraitSet::TOGGLE);
    });
    assert_eq!(ops, 0, "the mapping allocates nothing");
}

#[test]
fn each_container_kind_maps_to_its_type() {
    for (kind, expected) in [
        (ContainerKind::None, UIAccessibilityContainerType::None),
        (ContainerKind::List, UIAccessibilityContainerType::List),
        (
            ContainerKind::DataTable,
            UIAccessibilityContainerType::DataTable,
        ),
        (
            ContainerKind::Landmark,
            UIAccessibilityContainerType::Landmark,
        ),
        (
            ContainerKind::SemanticGroup,
            UIAccessibilityContainerType::SemanticGroup,
        ),
    ] {
        assert_eq!(container_type(kind), expected, "{kind:?}");
    }
}

/// This Mac's Catalyst has the iOS 17 symbols; an iOS 16 device lacks them, which the lookup of
/// a name no library defines stands for.
#[test]
fn the_ios_17_symbols_are_found_by_name() {
    assert_ne!(symbols::toggle_trait(), 0, "the toggle trait");
    assert!(symbols::priority_key().is_some(), "the priority key");
    assert!(symbols::priority_high().is_some(), "the high priority");
    assert!(symbols::constant_address(c"FramebindNoSuchSymbol").is_none());
    assert!(symbols::string_at(0).is_none(), "an absent string");
    let high = symbols::priority_high().map(|value| value.to_string());
    assert_eq!(high.as_deref(), Some("UIAccessibilityPriorityHigh"));
}

/// `objc2` drops ivars before the superclass's `dealloc`, which can call an element's methods
/// again: the ivars must stay valid then, so they have no drop glue.
#[test]
fn the_element_ivars_have_no_drop_glue() {
    assert!(!std::mem::needs_drop::<ElementIvars>());
}
