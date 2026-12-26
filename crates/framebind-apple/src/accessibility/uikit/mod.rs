// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The UIKit side of the adapter, on the iPhone and Mac Catalyst: [`UikitPort`], the element
//! port that makes the accessibility elements UIKit asks for, the element classes (`Element`,
//! `CustomAction`), and the posting of notifications.
//!
//! Main thread only: every method an element answers checks `MainThreadMarker::new()` and
//! answers nothing off it. No borrow of the shared state is held while an Objective-C message
//! is sent.

mod actions;
mod container;
mod element;
mod notify;
mod symbols;

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::{Rc, Weak};

use objc2::MainThreadMarker;
use objc2::rc::Retained;

use super::{ElementPort, NestedControls, Posting, Target};
use container::UikitShared;
use element::Element;

/// The element port of the iPhone and Mac Catalyst: it makes an element for a node when UIKit
/// first asks for it, keeps it in the shared map by node id, and posts the notifications.
///
/// What its two answers hand the export: `elements` an autoreleased `NSArray` (+0, valid until
/// the current autorelease pool drains; null with no tree), `element` an autoreleased element
/// (+0) or the host view itself (not retained), or null. Both are null off the main thread and
/// once the glue is gone.
///
/// The address `AppleAccessibility::attach` is given with this port must be a `UIView`
/// ([`ElementPort::is_view`], which the host asks first): the elements retain it as one, for their container
/// and their frames.
#[derive(Default)]
pub(crate) struct UikitPort {
    shared: Weak<UikitShared>,
}

impl UikitPort {
    /// The shared state and the main thread's marker, or `None`.
    fn reach(&self) -> Option<(MainThreadMarker, Rc<UikitShared>)> {
        Some((MainThreadMarker::new()?, self.shared.upgrade()?))
    }
}

impl ElementPort for UikitPort {
    type Element = Retained<Element>;

    const NESTED: NestedControls = NestedControls::Folded;

    const TELLS_VALUES: bool = false;

    const TELLS_FOCUS_AFTER_DROP: bool = false;

    unsafe fn is_view(address: NonNull<c_void>) -> bool {
        // SAFETY: the caller's duty, passed on.
        unsafe { container::is_view(address) }
    }

    fn install(&mut self, shared: Weak<UikitShared>) {
        self.shared = shared;
    }

    fn elements(&mut self) -> *mut c_void {
        self.reach().map_or(null_mut(), |(mtm, shared)| {
            container::view_elements(mtm, &shared)
        })
    }

    fn element(&mut self, target: Target) -> *mut c_void {
        self.reach().map_or(null_mut(), |(mtm, shared)| {
            container::hit(mtm, &shared, target)
        })
    }

    /// The port keeps nothing besides the map, which the glue drops.
    fn forget(&mut self) {}

    fn post(shared: &Rc<UikitShared>, posting: &Posting) {
        notify::post(shared, posting);
    }
}
