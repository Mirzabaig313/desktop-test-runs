// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The accessibility elements of the iPhone and Mac Catalyst. Main thread only: an element answers
//! nothing on another thread. No borrow of the shared state is held while an Objective-C message is
//! sent.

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

/// Makes an element when UIKit first asks for its node and keeps it in the shared map.
///
/// `elements` answers an autoreleased `NSArray` (+0) and `element` an autoreleased element (+0) or
/// the host view, which is not retained. Both are null off the main thread and once the glue is
/// gone.
#[derive(Default)]
pub(crate) struct UikitPort {
    shared: Weak<UikitShared>,
}

impl UikitPort {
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
        // SAFETY: the caller's duty.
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

    fn forget(&mut self) {}

    fn post(shared: &Rc<UikitShared>, posting: &Posting) {
        notify::post(shared, posting);
    }
}
