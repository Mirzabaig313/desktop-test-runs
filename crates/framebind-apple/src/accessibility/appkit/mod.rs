// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! The AppKit side of the adapter, on the native Mac: [`AppKitPort`], the element port that makes
//! the accessibility elements AppKit asks for, the element classes (`Element`, `CustomAction`), and
//! the posting of notifications.
//!
//! It differs from UIKit's in three things. A container (a group, a list, a dialog) is an element
//! that holds others. The controls inside a leaf, such as a password field's eye, are elements
//! right after it and not custom actions, as AppKit's own fields have them, so the keyboard focus
//! can be on one. And a control's new value is told.
//!
//! Main thread only: every method an element answers checks `MainThreadMarker::new()` and
//! answers nothing off it. No borrow of the shared state is held while an Objective-C message
//! is sent.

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

/// The element port of the native Mac: it makes an element for a node when AppKit first asks for
/// it, keeps it in the shared map by node id, and posts the notifications.
///
/// What its answers hand the export: `elements` an autoreleased `NSArray` (+0, valid until the
/// current autorelease pool drains; null with no tree), `element` an autoreleased element (+0) or
/// the host view itself (not retained), or null. All are null off the main thread and once the
/// glue is gone.
#[derive(Default)]
pub(crate) struct AppKitPort {
    shared: Weak<AppKitShared>,
}

impl AppKitPort {
    /// The shared state and the main thread's marker, or `None`.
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
        // SAFETY: the caller's duty, passed on.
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

    /// The port keeps nothing besides the map, which the glue drops.
    fn forget(&mut self) {}

    fn retire(gone: impl Iterator<Item = Retained<Element>>) {
        gone.for_each(notify::gone);
    }

    fn post(shared: &Rc<AppKitShared>, posting: &Posting) {
        notify::post(shared, posting);
    }
}
