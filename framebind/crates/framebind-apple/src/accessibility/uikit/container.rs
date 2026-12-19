// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The element map's side that sends messages: the host view, an element made when first asked
//! and kept by node id, an array of elements, and the view's answers to its two container
//! questions.
//!
//! A new element is made with no borrow of the map held (its init is an Objective-C message),
//! then kept; an element it replaces is released after the borrow ends.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::Rc;

use accesskit::{NodeId, TreeId};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSArray;
use objc2_ui_kit::UIView;

use super::element::Element;
use super::lookup::Lookup;
use crate::accessibility::mapping::{ElementRule, element_children};
use crate::accessibility::{Shared, Target};

/// The shared state with the UIKit port's elements.
pub(crate) type UikitShared = Shared<Retained<Element>>;

/// Whether the object at `address` is a `UIView` (`isKindOfClass:`).
///
/// # Safety
/// `address` points to a live Objective-C object for the call.
pub(crate) unsafe fn is_view(address: NonNull<c_void>) -> bool {
    // SAFETY: the caller's duty: a live object, read for this call only.
    let object = unsafe { address.cast::<AnyObject>().as_ref() };
    object.downcast_ref::<UIView>().is_some()
}

/// The host view, retained for the caller's use; `None` before attach and after the glue's drop.
pub(crate) fn view_of(shared: &UikitShared) -> Option<Retained<UIView>> {
    let address = shared.view()?;
    // SAFETY: the address is the one `AppleAccessibility::attach` kept, and
    // `AppleHost::accessibility_attach` gives it only after `is_view` said yes. The shell keeps the
    // view alive until `framebind_host_destroy` returns, and the glue forgets the address in
    // its drop, which that destroy runs, so a kept address points at a live view. Retaining it
    // sends no message to this crate's classes.
    unsafe { Retained::retain(address.as_ptr().cast::<UIView>()) }
}

/// The view as UIKit's `id`.
pub(crate) fn view_object(view: Retained<UIView>) -> Retained<AnyObject> {
    let responder = Retained::into_super(view);
    Retained::into_super(Retained::into_super(responder))
}

/// The element of `node`: the one the map keeps, or a new one, kept. `None` for the root (the
/// view stands for it), a node the tree lacks or hides (a kept element too: a node that turned
/// hidden keeps its element until it leaves the tree, but is not handed out), before attach,
/// while the tree or the map is borrowed, and when the initializer answers nil.
pub(crate) fn element_for(
    mtm: MainThreadMarker,
    shared: &Rc<UikitShared>,
    node: NodeId,
) -> Option<Retained<Element>> {
    let listed = shared.read_tree(|tree| {
        tree.state()
            .node_by_tree_local_id(node, TreeId::ROOT)
            .is_some_and(|found| !found.is_root() && ElementRule::of(&found) != ElementRule::Hidden)
    })?;
    if !listed {
        return None;
    }
    // Cloning retains the element: a runtime call, not a message to an element.
    if let Some(kept) = shared.read_elements(|map| map.get(&node).cloned())? {
        return Some(kept);
    }
    let view = view_of(shared)?;
    let element = Element::new(mtm, Lookup::new(Rc::downgrade(shared), node), &view)?;
    shared
        .insert_element(node, element.clone())
        .then_some(element)
}

/// The elements of `nodes`, in order; a node with no element is left out.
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

/// The view's `accessibilityElements`: the root's elements, as an autoreleased array (+0: the
/// caller does not own it, and it stays valid until the current autorelease pool drains). Null
/// with no tree.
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

/// The view's hit test answer for `target`: the view itself (not retained: the shell owns
/// it), or the target's element, autoreleased (+0). Null when there is no such element.
pub(crate) fn hit(mtm: MainThreadMarker, shared: &Rc<UikitShared>, target: Target) -> *mut c_void {
    match target {
        Target::View => shared.view().map_or(null_mut(), |view| view.as_ptr()),
        Target::Element(node) => element_for(mtm, shared, node).map_or(null_mut(), |element| {
            Retained::autorelease_ptr(element).cast()
        }),
    }
}
