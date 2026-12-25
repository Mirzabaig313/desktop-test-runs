// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The element map's side that sends messages: the host view, an element made when first asked and
//! kept by node id, an array of elements, and the view's answers.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::Rc;

use accesskit::NodeId;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSArray;

use super::element::Element;
use super::system::NSView;
use crate::accessibility::mapping::listed_children;
use crate::accessibility::{Lookup, Shared, Target};

/// The shared state with the AppKit port's elements.
pub(crate) type AppKitShared = Shared<Retained<Element>>;

/// Whether the object at `address` is an `NSView` (`isKindOfClass:`).
///
/// # Safety
/// `address` points to a live Objective-C object for the call.
pub(super) unsafe fn is_view(address: NonNull<c_void>) -> bool {
    // SAFETY: the caller's duty: a live object, read for this call only.
    let object = unsafe { address.cast::<AnyObject>().as_ref() };
    object.downcast_ref::<NSView>().is_some()
}

/// The host view, retained for the caller's use; `None` before attach and after the glue's drop.
pub(super) fn view_of(shared: &AppKitShared) -> Option<Retained<NSView>> {
    let address = shared.view()?;
    // SAFETY: the address is the one `AppleAccessibility::attach` kept, and
    // `AppleHost::accessibility_attach` gives it only after `is_view` said yes. The shell keeps the
    // view alive until `framebind_host_destroy` returns, and the glue forgets the address in
    // its drop, which that destroy runs, so a kept address points at a live view. Retaining it
    // sends no message to this crate's classes.
    unsafe { Retained::retain(address.as_ptr().cast::<NSView>()) }
}

/// The element of `node` ([`Shared::element_or_make`]); `None` when the initializer answers nil,
/// too. Before attach there is no tree, so no element.
pub(super) fn element_for(
    mtm: MainThreadMarker,
    shared: &Rc<AppKitShared>,
    node: NodeId,
) -> Option<Retained<Element>> {
    shared.element_or_make(node, || {
        Element::new(mtm, Lookup::new(Rc::downgrade(shared), node))
    })
}

/// The elements of `nodes`, in order; a node with no element is left out.
pub(super) fn array_of(
    mtm: MainThreadMarker,
    shared: &Rc<AppKitShared>,
    nodes: &[NodeId],
) -> Retained<NSArray<AnyObject>> {
    let elements: Vec<Retained<AnyObject>> = nodes
        .iter()
        .filter_map(|&node| element_for(mtm, shared, node))
        .map(Element::into_object)
        .collect();
    NSArray::from_retained_slice(&elements)
}

/// The view's `accessibilityChildren`: the root's elements, as an autoreleased array (+0: the
/// caller does not own it, and it stays valid until the current autorelease pool drains). Null
/// with no tree.
pub(super) fn view_elements(mtm: MainThreadMarker, shared: &Rc<AppKitShared>) -> *mut c_void {
    let ids: Option<Vec<NodeId>> = shared.read_tree(|tree| {
        listed_children(&tree.state().root())
            .iter()
            .map(|child| child.locate().0)
            .collect()
    });
    match ids {
        Some(ids) => Retained::autorelease_ptr(array_of(mtm, shared, &ids)).cast(),
        None => null_mut(),
    }
}

/// The object for `target`: the view itself (not retained: the shell owns it), or the target's
/// element, autoreleased (+0). Null when there is no such element.
pub(super) fn object_for(
    mtm: MainThreadMarker,
    shared: &Rc<AppKitShared>,
    target: Target,
) -> *mut c_void {
    match target {
        Target::View => shared.view().map_or(null_mut(), |view| view.as_ptr()),
        Target::Element(node) => element_for(mtm, shared, node).map_or(null_mut(), |element| {
            Retained::autorelease_ptr(element).cast()
        }),
    }
}
