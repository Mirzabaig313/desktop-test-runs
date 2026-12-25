// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! `Element`: one node of the app's tree as UIKit's accessibility element.
//!
//! An element keeps only its node's id and a weak reference to the shared state; it reads the
//! node through the mapping each time UIKit asks, so it keeps no text of the app. Every method:
//! - answers nothing (nil, 0, false, an empty array) off the main thread, after the host's
//!   destroy, for a node the tree no longer holds, and while the tree is borrowed;
//! - runs as one question, so a flush that comes meanwhile answers busy and is retried;
//! - reads plain values under the tree's borrow and sends every Objective-C message (a string,
//!   an array, a new element, a frame conversion) after the borrow ends;
//! - only queues an action, which the next flush runs.

use std::rc::Rc;

use accesskit::{Action, NodeId};
use accesskit_consumer::{NodeRef, common_filter};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObject, NSString};
use objc2_ui_kit::{
    UIAccessibilityContainerType, UIAccessibilityConvertFrameToScreenCoordinates,
    UIAccessibilityCustomAction, UIAccessibilityElement, UIAccessibilityTraitAdjustable,
    UIAccessibilityTraitAllowsDirectInteraction, UIAccessibilityTraitButton,
    UIAccessibilityTraitHeader, UIAccessibilityTraitImage, UIAccessibilityTraitLink,
    UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField, UIAccessibilityTraitSelected,
    UIAccessibilityTraitStaticText, UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits,
    UIResponder, UIView,
};

use super::UikitPort;
use super::actions::CustomAction;
use super::container::{UikitShared, array_of, element_for, view_object, view_of};
use super::symbols;
use crate::accessibility::mapping::{
    self, ContainerKind, ElementRule, Frame, TraitSet, custom_actions, element_children,
    scroll_action,
};
use crate::accessibility::{ElementPort, Lookup, Target};

/// An element's state: the way to its node.
pub(crate) struct ElementIvars {
    lookup: Lookup<Retained<Element>>,
}

define_class!(
    // SAFETY: `UIAccessibilityElement` asks of a subclass only that its designated initializer,
    // `initWithAccessibilityContainer:`, runs, which `Element::new` does. `Element`'s `Drop`
    // (below) calls no overridden method and retains nothing: it releases the lookup's weak
    // reference. Its ivars have no drop glue (`accessibility/lookup/mod.rs`), so a method the superclass's
    // `dealloc` calls afterwards reads valid ivars and answers nothing.
    #[unsafe(super(UIAccessibilityElement, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindAccessibilityElement"]
    #[ivars = ElementIvars]
    pub(crate) struct Element;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for Element {}

    // UIKit's questions.
    // SAFETY (every method of this block): each selector's argument and result types are the
    // ones UIKit's headers declare for it (`UIAccessibility.h`, `UIAccessibilityContainer.h`,
    // `UIAccessibilityElement.h`, `UITextInputTraits.h`), and a debug build's registration
    // checks each the superclass has against the superclass's. `performCustomAction:` is this
    // class's own: its argument is taken as any object and checked (`CustomAction` targets it,
    // `actions.rs`).
    impl Element {
        /// The parent's element, or the host view for a top-level node; computed when asked,
        /// since the tree's shape changes under a kept element.
        #[unsafe(method_id(accessibilityContainer))]
        fn container(&self) -> Option<Retained<AnyObject>> {
            self.answer(|mtm, shared| match self.lookup().container(shared, UikitPort::NESTED)? {
                Target::Element(id) => element_for(mtm, shared, id).map(Element::into_object),
                Target::View => view_of(shared).map(view_object),
            })
        }

        /// Kept as nothing: the container is computed (`accessibilityContainer`). A container
        /// UIKit stored at init would be returned by its own paths in place of ours (Flutter
        /// issue 54366).
        #[unsafe(method(setAccessibilityContainer:))]
        fn set_container(&self, _container: Option<&AnyObject>) {}

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            self.answer(|_, shared| self.read(shared, ElementRule::of))
                == Some(ElementRule::Leaf)
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn label(&self) -> Option<Retained<NSString>> {
            self.text(mapping::label)
        }

        #[unsafe(method_id(accessibilityValue))]
        fn value(&self) -> Option<Retained<NSString>> {
            self.text(mapping::value)
        }

        #[unsafe(method_id(accessibilityHint))]
        fn hint(&self) -> Option<Retained<NSString>> {
            self.text(mapping::hint)
        }

        #[unsafe(method(accessibilityTraits))]
        fn traits(&self) -> UIAccessibilityTraits {
            self.answer(|_, shared| self.read(shared, mapping::traits).map(uikit_traits))
                .unwrap_or(0)
        }

        /// The node's frame in the screen's points, converted by UIKit from the view's.
        #[unsafe(method(accessibilityFrame))]
        fn frame(&self) -> CGRect {
            self.answer(|_, shared| {
                let scale = shared.scale();
                let frame = self.read(shared, |node| mapping::frame(node, scale))?;
                Some(screen_frame(frame, &*view_of(shared)?))
            })
            .unwrap_or(CGRect::ZERO)
        }

        /// A container's elements, made on first ask; a leaf lists none.
        #[unsafe(method_id(accessibilityElements))]
        fn elements(&self) -> Option<Retained<NSArray<AnyObject>>> {
            self.answer(|mtm, shared| {
                let ids: Vec<NodeId> = self.read(shared, |node| {
                    element_children(node).map(|child| child.locate().0).collect()
                })?;
                Some(array_of(mtm, shared, &ids))
            })
        }

        #[unsafe(method(accessibilityContainerType))]
        fn container_type(&self) -> UIAccessibilityContainerType {
            self.answer(|_, shared| self.read(shared, mapping::container_kind).map(container_type))
                .unwrap_or(UIAccessibilityContainerType::None)
        }

        /// A dialog or a sheet the core shows modal holds VoiceOver inside it.
        #[unsafe(method(accessibilityViewIsModal))]
        fn is_modal(&self) -> bool {
            self.answer(|_, shared| self.read(shared, mapping::is_modal_group)) == Some(true)
        }

        /// One action per extra action of the node, named by its label, in tree order; nil when
        /// it has none.
        #[unsafe(method_id(accessibilityCustomActions))]
        fn custom_actions(&self) -> Option<Retained<NSArray<UIAccessibilityCustomAction>>> {
            self.answer(|mtm, shared| {
                let actions: Vec<(NodeId, String)> =
                    self.read(shared, |node| custom_actions(node).collect())?;
                if actions.is_empty() {
                    return None;
                }
                let made: Vec<Retained<UIAccessibilityCustomAction>> = actions
                    .iter()
                    .filter_map(|(id, name)| {
                        let name = NSString::from_str(name);
                        CustomAction::new(mtm, *id, &name, self).map(Retained::into_super)
                    })
                    .collect();
                Some(NSArray::from_retained_slice(&made))
            })
        }

        /// True for a masked secret's field; false for a shown one, which reads out
        /// (D-SEC-23 a).
        #[unsafe(method(isSecureTextEntry))]
        fn is_secure(&self) -> bool {
            self.answer(|_, shared| self.read(shared, |node| node.is_password_input()))
                == Some(true)
        }

        #[unsafe(method(accessibilityActivate))]
        fn activate(&self) -> bool {
            self.act(|| Some(Action::Click), |node| node.is_clickable(&common_filter))
        }

        #[unsafe(method(accessibilityIncrement))]
        fn increment(&self) {
            self.act(|| Some(Action::Increment), |node| {
                node.supports_increment(&common_filter)
            });
        }

        #[unsafe(method(accessibilityDecrement))]
        fn decrement(&self) {
            self.act(|| Some(Action::Decrement), |node| {
                node.supports_decrement(&common_filter)
            });
        }

        /// `direction` is UIKit's raw `UIAccessibilityScrollDirection`: a number outside its six
        /// answers false.
        #[unsafe(method(accessibilityScroll:))]
        fn scroll(&self, direction: isize) -> bool {
            let action = || scroll_action(direction);
            self.act(action, |node| {
                action().is_some_and(|action| node.supports_action(action, &common_filter))
            })
        }

        /// A `CustomAction`'s selector: queues a click on the action's node when the action is
        /// one of this node's extra actions. Any other object, a stale action and a node the
        /// tree no longer holds answer false.
        #[unsafe(method(performCustomAction:))]
        fn perform_custom_action(&self, action: Option<&AnyObject>) -> bool {
            self.answer(|_, shared| {
                let id = action?.downcast_ref::<CustomAction>()?.node();
                Some(self.lookup().perform(shared, id))
            }) == Some(true)
        }

        /// VoiceOver's cursor is on this element: the app's focus moving here needs no notice.
        #[unsafe(method(accessibilityElementDidBecomeFocused))]
        fn did_become_focused(&self) {
            self.answer(|_, shared| {
                self.read(shared, |_| ())?;
                shared.set_platform_focus(Some(self.node()));
                Some(())
            });
        }

        #[unsafe(method(accessibilityElementDidLoseFocus))]
        fn did_lose_focus(&self) {
            self.answer(|_, shared| {
                if shared.platform_focus() == Some(self.node()) {
                    shared.set_platform_focus(None);
                }
                Some(())
            });
        }
    }
);

/// Runs before the ivars go and before the superclass's `dealloc`, which can ask
/// `accessibilityContainer`: the element answers nothing from here on.
impl Drop for Element {
    fn drop(&mut self) {
        // The last release can come from another thread (an autorelease pool there, or a
        // release inside UIKit). The `Weak`'s count is not atomic and the main thread may use
        // the same `Rc` then, so off the main thread the `Weak` is left as it is: its count is
        // leaked, which is a leak of the shared state's allocation, not undefined behaviour.
        if MainThreadMarker::new().is_some() {
            self.ivars().lookup.release();
        }
    }
}

impl Element {
    /// The element of `lookup`'s node, with the host view as its container at init; `None`
    /// when the initializer answers nil.
    pub(crate) fn new(
        mtm: MainThreadMarker,
        lookup: Lookup<Retained<Element>>,
        view: &UIView,
    ) -> Option<Retained<Element>> {
        let this = Element::alloc(mtm).set_ivars(ElementIvars { lookup });
        let container: &AnyObject = view.as_ref();
        // SAFETY: `initWithAccessibilityContainer:` is the superclass's designated initializer,
        // given an object as its header declares. The view stands in as the container at init,
        // as Flutter's adapter does; `accessibilityContainer` answers the real one.
        unsafe { msg_send![super(this), initWithAccessibilityContainer: container] }
    }

    /// The element as the object UIKit takes in arrays and notifications.
    pub(crate) fn into_object(this: Retained<Element>) -> Retained<AnyObject> {
        let responder = Retained::into_super(Retained::into_super(this));
        object_of(Retained::into_super(responder))
    }

    fn lookup(&self) -> &Lookup<Retained<Element>> {
        &self.ivars().lookup
    }

    fn node(&self) -> NodeId {
        self.lookup().node()
    }

    /// Runs `body` as one question, on the main thread, while the glue lives; `None` otherwise
    /// and after a panic in `body` ([`Lookup::ask`]). Every message a method sends runs inside
    /// `body`, so no panic leaves the method.
    fn answer<T>(
        &self,
        body: impl FnOnce(MainThreadMarker, &Rc<UikitShared>) -> Option<T>,
    ) -> Option<T> {
        let mtm = MainThreadMarker::new()?;
        self.lookup().ask(|shared| body(mtm, shared))
    }

    /// Runs `read` on the node under the tree's borrow.
    fn read<T>(&self, shared: &UikitShared, read: impl FnOnce(&NodeRef) -> T) -> Option<T> {
        self.lookup().read(shared, read)
    }

    /// The text `read` gives, as a string made after the borrow ends.
    fn text(&self, read: impl FnOnce(&NodeRef) -> Option<String>) -> Option<Retained<NSString>> {
        self.answer(|_, shared| {
            let text = self.read(shared, read).flatten()?;
            Some(NSString::from_str(&text))
        })
    }

    /// Queues the action `action` gives when `supported` says the node takes it; true when
    /// queued.
    fn act(
        &self,
        action: impl FnOnce() -> Option<Action>,
        supported: impl FnOnce(&NodeRef) -> bool,
    ) -> bool {
        self.answer(|_, shared| Some(self.lookup().act(shared, action()?, supported))) == Some(true)
    }
}

/// `object` as UIKit's `id`.
fn object_of(object: Retained<NSObject>) -> Retained<AnyObject> {
    Retained::into_super(object)
}

/// UIKit's traits for `set`. The toggle trait comes from the run-time lookup, so an iOS 16
/// device gets none.
pub(crate) fn uikit_traits(set: TraitSet) -> UIAccessibilityTraits {
    // SAFETY: each is a UIKit `const UIAccessibilityTraits` global that iOS 16 defines (iOS 6
    // or earlier); reading one copies a `u64`.
    let constants = unsafe {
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
    };
    let mut traits = constants
        .iter()
        .filter(|(bit, _)| set.contains(*bit))
        .fold(0, |traits, (_, constant)| traits | constant);
    if set.contains(TraitSet::TOGGLE) {
        traits |= symbols::toggle_trait();
    }
    traits
}

/// UIKit's container type for `kind`.
pub(crate) fn container_type(kind: ContainerKind) -> UIAccessibilityContainerType {
    match kind {
        ContainerKind::None => UIAccessibilityContainerType::None,
        ContainerKind::List => UIAccessibilityContainerType::List,
        ContainerKind::DataTable => UIAccessibilityContainerType::DataTable,
        ContainerKind::Landmark => UIAccessibilityContainerType::Landmark,
        ContainerKind::SemanticGroup => UIAccessibilityContainerType::SemanticGroup,
    }
}

/// `frame`, in the view's points, as a rectangle in the screen's points.
fn screen_frame(frame: Frame, view: &UIView) -> CGRect {
    let local = match frame {
        Frame::Rect([x, y, width, height]) => {
            CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
        }
        Frame::ViewBounds => view.bounds(),
        Frame::Zero => return CGRect::ZERO,
    };
    UIAccessibilityConvertFrameToScreenCoordinates(local, view)
}
