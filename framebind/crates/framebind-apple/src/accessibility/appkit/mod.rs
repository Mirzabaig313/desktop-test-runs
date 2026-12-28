// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The accessibility elements of the native Mac. Three things differ from UIKit. A container, such
//! as a list or a dialog, is an element that holds others. The controls inside a leaf, such as a
//! password field's eye, are elements after it, so that the keyboard focus can be on one. And a
//! control's new value is told.
//!
//! Main thread only: an element answers nothing on another thread. No borrow of the shared state is
//! held while an Objective-C message is sent.

mod actions;
mod container;
mod describe;
mod element;
mod notify;
mod system;

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::rc::{Rc, Weak};

use objc2::MainThreadMarker;
use objc2::rc::Retained;

use super::{ElementPort, NestedControls, Posting, Target};
use container::AppKitShared;
use element::Element;

/// Makes an element when AppKit first asks for its node and keeps it in the shared map.
///
/// `elements` answers an autoreleased `NSArray` (+0) and `element` an autoreleased element (+0) or
/// the host view, which is not retained. Both are null off the main thread and once the glue is
/// gone.
#[derive(Default)]
pub(crate) struct AppKitPort {
    shared: Weak<AppKitShared>,
}

impl AppKitPort {
    fn reach(&self) -> Option<(MainThreadMarker, Rc<AppKitShared>)> {
        Some((MainThreadMarker::new()?, self.shared.upgrade()?))
    }
}

impl ElementPort for AppKitPort {
    type Element = Retained<Element>;

    const NESTED: NestedControls = NestedControls::Listed;

    const TELLS_VALUES: bool = true;

    const TELLS_FOCUS_AFTER_DROP: bool = true;

    unsafe fn is_view(address: NonNull<c_void>) -> bool {
        // SAFETY: the caller's duty.
        unsafe { container::is_view(address) }
    }

    fn install(&mut self, shared: Weak<AppKitShared>) {
        self.shared = shared;
    }

    fn elements(&mut self) -> *mut c_void {
        self.reach().map_or(null_mut(), |(mtm, shared)| {
            container::view_elements(mtm, &shared)
        })
    }

    fn element(&mut self, target: Target) -> *mut c_void {
        self.reach().map_or(null_mut(), |(mtm, shared)| {
            container::object_for(mtm, &shared, target)
        })
    }

    fn forget(&mut self) {}

    fn retire(gone: impl Iterator<Item = Retained<Element>>) {
        gone.for_each(notify::gone);
    }

    fn post(shared: &Rc<AppKitShared>, posting: &Posting) {
        notify::post(shared, posting);
    }
}
