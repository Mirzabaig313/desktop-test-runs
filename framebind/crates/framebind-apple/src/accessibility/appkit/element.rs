// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! `Element`: one node of the app's tree as AppKit's accessibility element.
//!
//! An element keeps only its node's id and a weak reference to the shared state; it reads the
//! node through the mapping each time AppKit asks, so it keeps no text of the app. Every method:
//! - answers nothing (nil, 0, false, an empty array) off the main thread, after the host's
//!   destroy, for a node the tree no longer holds, and while the tree is borrowed;
//! - runs as one question, so a flush that comes meanwhile answers busy and is retried;
//! - reads plain values under the tree's borrow and sends every Objective-C message (a string,
//!   an array, a new element, a frame conversion) after the borrow ends;
//! - only queues an action, which the next flush runs.
//!
//! One class stands for every kind of element, so `isAccessibilitySelectorAllowed:` says which
//! actions and attributes this one has. AppKit also asks it about selectors of its own; those are
//! the superclass's to answer. No method sets a value: a process with the Accessibility permission
//! can press and move the focus, and write into no field.

use std::rc::Rc;

use accesskit::{Action, NodeId};
use accesskit_consumer::{NodeRef, common_filter};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSNumber, NSString};

use super::AppKitPort;
use super::actions::CustomAction;
use super::container::{AppKitShared, array_of, element_for, view_of};
use super::describe::{self, Value};
use super::system::{
    NSAccessibilityElement, NSView, frame_on_screen, role_description, unignored_ancestor,
};
use crate::accessibility::mapping::{
    self, ElementRule, Frame, extra_actions, focus_reader, is_modal_group, listed_children,
};
use crate::accessibility::{ElementPort, Lookup, Target};

/// An element's state: the way to its node.
pub(crate) struct ElementIvars {
    lookup: Lookup<Retained<Element>>,
}

define_class!(
    // SAFETY: `NSAccessibilityElement` asks of a subclass only that its initializer, `init`, runs,
    // which `Element::new` does. `Element`'s `Drop` (below) calls no overridden method and retains
    // nothing: it releases the lookup's weak reference. Its ivars have no drop glue
    // (`accessibility/lookup/mod.rs`), so a method the superclass's `dealloc` would call
    // afterwards reads valid ivars and answers nothing.
    #[unsafe(super(NSAccessibilityElement, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "FramebindAccessibilityElement"]
    #[ivars = ElementIvars]
    pub(crate) struct Element;

    // SAFETY: `NSObjectProtocol` asks nothing more of a subclass of `NSObject`.
    unsafe impl NSObjectProtocol for Element {}

    // AppKit's questions.
    // SAFETY (every method of this block): each selector's argument and result types are the
    // ones AppKit's headers declare for it (`NSAccessibilityProtocols.h`, and `NSAccessibility.h`
    // for `accessibilityActionNames`, `accessibilityPerformAction:` and
    // `accessibilityNotifiesWhenDestroyed`), and a debug build's registration checks each the
    // superclass has against the superclass's. `performCustomAction:` is this class's own: its
    // argument is taken as any object and checked (`CustomAction` targets it, `actions.rs`).
    impl Element {
        /// The element that holds this one, or for a top-level one what AppKit shows in place of
        /// the host view; computed when asked, since the tree's shape changes under a kept
        /// element.
        #[unsafe(method_id(accessibilityParent))]
        fn parent(&self) -> Option<Retained<AnyObject>> {
            self.answer(|mtm, shared| {
                match self.lookup().container(shared, AppKitPort::NESTED)? {
                    Target::Element(id) => element_for(mtm, shared, id).map(Element::into_object),
                    Target::View => unignored_ancestor(&*view_of(shared)?),
                }
            })
        }

        #[unsafe(method_id(accessibilityWindow))]
        fn window(&self) -> Option<Retained<AnyObject>> {
            self.own_window()
        }

        #[unsafe(method_id(accessibilityTopLevelUIElement))]
        fn top_level(&self) -> Option<Retained<AnyObject>> {
            self.own_window()
        }

        /// A leaf and a container both are: a container is a group, a list or a dialog here.
        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            self.answer(|_, shared| self.read(shared, ElementRule::of))
                .is_some_and(|rule| rule != ElementRule::Hidden)
        }

        #[unsafe(method_id(accessibilityRole))]
        fn role(&self) -> Option<Retained<NSString>> {
            self.name(|node| Some(describe::kind(node).role))
        }

        #[unsafe(method_id(accessibilitySubrole))]
        fn subrole(&self) -> Option<Retained<NSString>> {
            self.name(|node| describe::kind(node).subrole)
        }

        /// A dialog is said as the system says one: its role alone would be said as a group. Every
        /// other element's words are the superclass's, from the role and the subrole.
        #[unsafe(method_id(accessibilityRoleDescription))]
        fn role_description(&self) -> Option<Retained<NSString>> {
            let dialog = self.answer(|_, shared| {
                let kind = self.read(shared, describe::kind)?;
                role_description("AXWindow", kind.subrole.filter(|&name| name == "AXDialog")?)
            });
            dialog.or_else(|| {
                // SAFETY: the superclass's own getter, which returns a string or nil.
                unsafe { msg_send![super(self), accessibilityRoleDescription] }
            })
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn label(&self) -> Option<Retained<NSString>> {
            self.text(describe::label)
        }

        #[unsafe(method_id(accessibilityValue))]
        fn value(&self) -> Option<Retained<AnyObject>> {
            self.answer(|_, shared| {
                Some(match self.read(shared, describe::value).flatten()? {
                    Value::Text(text) => string_object(&text),
                    Value::Number(number) => number_object(&NSNumber::new_f64(number)),
                    Value::Whole(number) => number_object(&NSNumber::new_i64(number)),
                })
            })
        }

        /// The length of the text `accessibilityValue` gives, in UTF-16 units as an `NSString`
        /// counts: a masked field's bullets, never its typed text. 0 for a value that is no text.
        #[unsafe(method(accessibilityNumberOfCharacters))]
        fn number_of_characters(&self) -> isize {
            self.answer(|_, shared| match self.read(shared, describe::value).flatten()? {
                Value::Text(text) => isize::try_from(text.encode_utf16().count()).ok(),
                Value::Number(_) | Value::Whole(_) => None,
            })
            .unwrap_or(0)
        }

        #[unsafe(method_id(accessibilityValueDescription))]
        fn value_description(&self) -> Option<Retained<NSString>> {
            self.text(describe::value_description)
        }

        #[unsafe(method_id(accessibilityMinValue))]
        fn min_value(&self) -> Option<Retained<AnyObject>> {
            self.number(|node| node.min_numeric_value())
        }

        #[unsafe(method_id(accessibilityMaxValue))]
        fn max_value(&self) -> Option<Retained<AnyObject>> {
            self.number(|node| node.max_numeric_value())
        }

        #[unsafe(method_id(accessibilityHelp))]
        fn help(&self) -> Option<Retained<NSString>> {
            self.text(mapping::hint)
        }

        /// The node's frame in the screen's points, converted by AppKit from the view's.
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
        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray<AnyObject>>> {
            self.answer(|mtm, shared| {
                let ids: Vec<NodeId> = self.read(shared, |node| {
                    listed_children(node).iter().map(|child| child.locate().0).collect()
                })?;
                Some(array_of(mtm, shared, &ids))
            })
        }

        /// One action per extra action of the node, named by its label, in tree order; nil when
        /// it has none.
        #[unsafe(method_id(accessibilityCustomActions))]
        fn custom_actions(&self) -> Option<Retained<NSArray<AnyObject>>> {
            self.answer(|mtm, shared| {
                let actions: Vec<(NodeId, String)> =
                    self.read(shared, |node| extra_actions(node).collect())?;
                if actions.is_empty() {
                    return None;
                }
                let made: Vec<Retained<AnyObject>> = actions
                    .iter()
                    .filter_map(|(id, name)| {
                        let action = CustomAction::new(mtm, *id, &NSString::from_str(name), self)?;
                        let action = Retained::into_super(Retained::into_super(action));
                        Some(Retained::into_super(action))
                    })
                    .collect();
                Some(NSArray::from_retained_slice(&made))
            })
        }

        #[unsafe(method(isAccessibilityEnabled))]
        fn is_enabled(&self) -> bool {
            self.is(|node| !node.is_disabled())
        }

        #[unsafe(method(isAccessibilitySelected))]
        fn is_selected(&self) -> bool {
            self.is(|node| describe::is_chosen(node) == Some(true))
        }

        /// A dialog or a sheet the core shows modal holds VoiceOver inside it.
        #[unsafe(method(isAccessibilityModal))]
        fn is_modal(&self) -> bool {
            self.is(is_modal_group)
        }

        /// Whether the app's focus is on this element.
        #[unsafe(method(isAccessibilityFocused))]
        fn is_focused(&self) -> bool {
            self.answer(|_, shared| {
                shared.read_tree(|tree| {
                    let focus = tree.state().focus()?;
                    Some(focus_reader(&focus, AppKitPort::NESTED)?.locate().0 == self.node())
                })?
            }) == Some(true)
        }

        /// An assistive technology moves the keyboard focus here. Taking it away is not asked of
        /// the app: the focus goes to another element.
        #[unsafe(method(setAccessibilityFocused:))]
        fn set_focused(&self, focused: bool) {
            if focused {
                self.act(Action::Focus);
            }
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            self.act(Action::Click)
        }

        #[unsafe(method(accessibilityPerformIncrement))]
        fn increment(&self) -> bool {
            self.act(Action::Increment)
        }

        #[unsafe(method(accessibilityPerformDecrement))]
        fn decrement(&self) -> bool {
            self.act(Action::Decrement)
        }

        /// The page scrolls there is room for, as `NSScrollView` lists its own. The protocol has no
        /// selector for them, so they go through the older pair of methods; AppKit adds the
        /// actions of the selectors above by itself.
        #[unsafe(method_id(accessibilityActionNames))]
        fn action_names(&self) -> Retained<NSArray<NSString>> {
            let names = self
                .answer(|_, shared| self.read(shared, describe::page_names))
                .unwrap_or_default();
            let names: Vec<Retained<NSString>> =
                names.iter().map(|name| NSString::from_str(name)).collect();
            NSArray::from_retained_slice(&names)
        }

        /// Queues a page scroll. Any other name goes to the superclass, which knows the actions of
        /// the selectors above.
        #[unsafe(method(accessibilityPerformAction:))]
        fn perform_action(&self, action: &NSString) {
            match describe::page_action(&action.to_string()) {
                Some(action) => {
                    self.act(action);
                }
                // SAFETY: the superclass's own method, with the argument it was given.
                None => unsafe { msg_send![super(self), accessibilityPerformAction: action] },
            }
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

        /// Which of this class's selectors this element answers to.
        #[unsafe(method(isAccessibilitySelectorAllowed:))]
        fn is_selector_allowed(&self, selector: Sel) -> bool {
            match self.offers(selector) {
                Some(offered) => offered,
                // SAFETY: the superclass's own method, with the argument it was given.
                None => unsafe { msg_send![super(self), isAccessibilitySelectorAllowed: selector] },
            }
        }

        /// The glue tells when an element goes (`notify::gone`), which AppKit asks of an object
        /// that posts notifications.
        #[unsafe(method(accessibilityNotifiesWhenDestroyed))]
        fn notifies_when_destroyed(&self) -> bool {
            true
        }
    }
);

/// Runs before the ivars go and before the superclass's `dealloc`: the element answers nothing
/// from here on.
impl Drop for Element {
    fn drop(&mut self) {
        // The last release can come from another thread (an autorelease pool there, or a
        // release inside AppKit). The `Weak`'s count is not atomic and the main thread may use
        // the same `Rc` then, so off the main thread the `Weak` is left as it is: its count is
        // leaked, which is a leak of the shared state's allocation, not undefined behaviour.
        if MainThreadMarker::new().is_some() {
            self.ivars().lookup.release();
        }
    }
}

impl Element {
    /// The element of `lookup`'s node; `None` when the initializer answers nil.
    pub(super) fn new(
        mtm: MainThreadMarker,
        lookup: Lookup<Retained<Element>>,
    ) -> Option<Retained<Element>> {
        let this = Element::alloc(mtm).set_ivars(ElementIvars { lookup });
        // SAFETY: `init` is the superclass's initializer, inherited from `NSObject`.
        unsafe { msg_send![super(this), init] }
    }

    /// The element as the object AppKit takes in arrays and notifications.
    pub(super) fn into_object(this: Retained<Element>) -> Retained<AnyObject> {
        let element = Retained::into_super(this);
        Retained::into_super(Retained::into_super(element))
    }

    fn lookup(&self) -> &Lookup<Retained<Element>> {
        &self.ivars().lookup
    }

    fn node(&self) -> NodeId {
        self.lookup().node()
    }

    /// Runs `body` as one question, on the main thread, while the glue lives; `None` otherwise
    /// and after a panic in `body` ([`Lookup::ask`]). Every message a method sends to anything but
    /// the superclass runs inside `body`, so no panic leaves the method.
    fn answer<T>(
        &self,
        body: impl FnOnce(MainThreadMarker, &Rc<AppKitShared>) -> Option<T>,
    ) -> Option<T> {
        let mtm = MainThreadMarker::new()?;
        self.lookup().ask(|shared| body(mtm, shared))
    }

    /// Runs `read` on the node under the tree's borrow.
    fn read<T>(&self, shared: &AppKitShared, read: impl FnOnce(&NodeRef) -> T) -> Option<T> {
        self.lookup().read(shared, read)
    }

    /// Whether `read` holds for the node; false for a node that is gone.
    fn is(&self, read: impl FnOnce(&NodeRef) -> bool) -> bool {
        self.answer(|_, shared| self.read(shared, read)) == Some(true)
    }

    /// The text `read` gives, as a string made after the borrow ends.
    fn text(&self, read: impl FnOnce(&NodeRef) -> Option<String>) -> Option<Retained<NSString>> {
        self.answer(|_, shared| {
            let text = self.read(shared, read).flatten()?;
            Some(NSString::from_str(&text))
        })
    }

    /// The window the view is in, for an element whose node is there.
    fn own_window(&self) -> Option<Retained<AnyObject>> {
        self.answer(|_, shared| {
            self.read(shared, |_| ())?;
            view_of(shared)?.window()
        })
    }

    /// The fixed name `read` gives.
    fn name(
        &self,
        read: impl FnOnce(&NodeRef) -> Option<&'static str>,
    ) -> Option<Retained<NSString>> {
        self.answer(|_, shared| Some(NSString::from_str(self.read(shared, read).flatten()?)))
    }

    /// The number `read` gives, as an object.
    fn number(&self, read: impl FnOnce(&NodeRef) -> Option<f64>) -> Option<Retained<AnyObject>> {
        self.answer(|_, shared| {
            let number = self.read(shared, read).flatten()?;
            Some(number_object(&NSNumber::new_f64(number)))
        })
    }

    /// Queues `action` when the node takes it; true when queued.
    fn act(&self, action: Action) -> bool {
        self.answer(|_, shared| {
            Some(
                self.lookup()
                    .act(shared, action, |node| takes(node, action)),
            )
        }) == Some(true)
    }

    /// Whether this element has the action or the attribute of `selector`; `None` for a selector
    /// that does not depend on the element.
    fn offers(&self, selector: Sel) -> Option<bool> {
        let offered: fn(&NodeRef) -> bool = if selector == sel!(accessibilityPerformPress) {
            |node| takes(node, Action::Click)
        } else if selector == sel!(accessibilityPerformIncrement) {
            |node| takes(node, Action::Increment)
        } else if selector == sel!(accessibilityPerformDecrement) {
            |node| takes(node, Action::Decrement)
        } else if selector == sel!(setAccessibilityFocused:) {
            |node| takes(node, Action::Focus)
        } else if selector == sel!(isAccessibilitySelected) {
            |node| describe::is_chosen(node).is_some()
        } else if selector == sel!(accessibilityValueDescription) {
            |node| describe::value_description(node).is_some()
        } else if selector == sel!(accessibilityMinValue) || selector == sel!(accessibilityMaxValue)
        {
            |node| node.numeric_value().is_some()
        } else {
            return None;
        };
        Some(self.is(offered))
    }
}

/// Whether `node` takes `action`.
fn takes(node: &NodeRef, action: Action) -> bool {
    match action {
        Action::Click => node.is_clickable(&common_filter),
        _ => node.supports_action(action, &common_filter),
    }
}

fn string_object(text: &str) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(NSString::from_str(text)))
}

/// `number` as AppKit's `id`.
fn number_object(number: &NSNumber) -> Retained<AnyObject> {
    let object: &AnyObject = number.as_ref();
    object.retain()
}

/// `frame`, in the view's points from its top left, as a rectangle in the screen's points. A
/// plain `NSView` has its origin at the bottom left, so y is turned over.
fn screen_frame(frame: Frame, view: &NSView) -> CGRect {
    let bounds = view.bounds();
    let local = match frame {
        Frame::Rect([x, y, width, height]) => {
            let y = if view.is_flipped() {
                y
            } else {
                bounds.size.height - y - height
            };
            CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
        }
        Frame::ViewBounds => bounds,
        Frame::Zero => return CGRect::ZERO,
    };
    frame_on_screen(view, local)
}
