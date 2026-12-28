// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! Makes the elements and answers the view's questions with them. A new element is made with no
//! borrow of the map held, since its init is an Objective-C message.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::Rc;

use accesskit::NodeId;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSArray;
use objc2_ui_kit::UIView;

use super::element::Element;
use crate::accessibility::mapping::element_children;
use crate::accessibility::{Lookup, Shared, Target};

pub(crate) type UikitShared = Shared<Retained<Element>>;

/// Whether the object at `address` is a `UIView`.
///
/// # Safety
/// `address` points to a live Objective-C object for the call.
pub(crate) unsafe fn is_view(address: NonNull<c_void>) -> bool {
    // SAFETY: the caller's duty. The object is read for this call only.
    let object = unsafe { address.cast::<AnyObject>().as_ref() };
    object.downcast_ref::<UIView>().is_some()
}

/// The host view. `None` before attach and after the glue's drop.
pub(crate) fn view_of(shared: &UikitShared) -> Option<Retained<UIView>> {
    let address = shared.view()?;
    // SAFETY: `AppleHost::accessibility_attach` keeps the address only of a `UIView`. The shell
    // keeps that view alive until `framebind_host_destroy` returns, and destroy drops the glue,
    // which forgets the address.
    unsafe { Retained::retain(address.as_ptr().cast::<UIView>()) }
}

pub(crate) fn view_object(view: Retained<UIView>) -> Retained<AnyObject> {
    let responder = Retained::into_super(view);
    Retained::into_super(Retained::into_super(responder))
}

/// `None` also before attach and when the initializer answers nil.
pub(crate) fn element_for(
    mtm: MainThreadMarker,
    shared: &Rc<UikitShared>,
    node: NodeId,
) -> Option<Retained<Element>> {
    shared.element_or_make(node, || {
        let view = view_of(shared)?;
        Element::new(mtm, Lookup::new(Rc::downgrade(shared), node), &view)
    })
}

/// The elements of `nodes` in order, without those that have none.
pub(crate) fn array_of(
    mtm: MainThreadMarker,
    shared: &Rc<UikitShared>,
    nodes: &[NodeId],
) -> Retained<NSArray<AnyObject>> {
    let elements: Vec<Retained<AnyObject>> = nodes
        .iter()
        .filter_map(|&node| element_for(mtm, shared, node))
        .map(Element::into_object)
        .collect();
    NSArray::from_retained_slice(&elements)
}

/// The root's elements as an autoreleased array (+0), or null with no tree.
pub(crate) fn view_elements(mtm: MainThreadMarker, shared: &Rc<UikitShared>) -> *mut c_void {
    let ids: Option<Vec<NodeId>> = shared.read_tree(|tree| {
        element_children(&tree.state().root())
            .map(|child| child.locate().0)
            .collect()
    });
    match ids {
        Some(ids) => Retained::autorelease_ptr(array_of(mtm, shared, &ids)).cast(),
        None => null_mut(),
    }
}

/// The view, not retained, or the target's element, autoreleased (+0). Null when there is no such
/// element.
pub(crate) fn hit(mtm: MainThreadMarker, shared: &Rc<UikitShared>, target: Target) -> *mut c_void {
    match target {
        Target::View => shared.view().map_or(null_mut(), |view| view.as_ptr()),
        Target::Element(node) => element_for(mtm, shared, node).map_or(null_mut(), |element| {
            Retained::autorelease_ptr(element).cast()
        }),
    }
}
