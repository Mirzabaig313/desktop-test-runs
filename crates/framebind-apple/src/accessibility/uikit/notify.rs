// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.

//! Posts one update's notifications. The caller's guard of the host is gone and no borrow of the
//! shared state is held, since UIKit may ask an element at once.

use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSAttributedString, NSDictionary, NSNumber, NSString};
use objc2_ui_kit::{
    UIAccessibilityAnnouncementNotification, UIAccessibilityLayoutChangedNotification,
    UIAccessibilityPostNotification,
};

use super::container::{UikitShared, element_for, view_object, view_of};
use super::element::Element;
use super::symbols;
use crate::accessibility::mapping::Priority;
use crate::accessibility::{Layout, Posting, Target};

/// Posts the layout change, then the announcements in order. Does nothing off the main thread.
pub(crate) fn post(shared: &Rc<UikitShared>, posting: &Posting) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    match posting.layout() {
        Layout::None => {}
        Layout::Changed => layout_changed(None),
        Layout::Focus(Target::View) => layout_changed(view_of(shared).map(view_object)),
        Layout::Focus(Target::Element(node)) => {
            layout_changed(element_for(mtm, shared, node).map(Element::into_object));
        }
    }
    for announcement in posting.plan().announcements() {
        announce(announcement.text(), announcement.priority());
    }
}

/// `focus` is what VoiceOver moves to.
fn layout_changed(focus: Option<Retained<AnyObject>>) {
    // SAFETY: the notification takes an element, a view or nil (`UIAccessibility.h`). iOS 16 has
    // the constant.
    unsafe {
        UIAccessibilityPostNotification(UIAccessibilityLayoutChangedNotification, focus.as_deref());
    }
}

/// VoiceOver finishes what it says before a polite announcement. An assertive one is not queued and
/// has the high priority from iOS 17.
fn announce(text: &str, priority: Priority) {
    let text = NSString::from_str(text);
    let queued = NSNumber::new_bool(priority == Priority::Low);
    // SAFETY: a constant string of UIKit's that iOS 16 has.
    #[expect(
        deprecated,
        reason = "the priority key that replaces it is iOS 17's; iOS 16 has only this one"
    )]
    let queue_key: &NSString =
        unsafe { objc2_ui_kit::UIAccessibilitySpeechAttributeQueueAnnouncement };
    let high = (priority == Priority::High)
        .then(|| symbols::priority_key().zip(symbols::priority_high()))
        .flatten();
    let attributes = match high {
        Some((key, value)) => NSDictionary::<NSString, AnyObject>::from_slices(
            &[queue_key, key],
            &[queued.as_ref(), value.as_ref()],
        ),
        None => NSDictionary::<NSString, AnyObject>::from_slices(&[queue_key], &[queued.as_ref()]),
    };
    // SAFETY: each key has the value type UIKit documents: an `NSNumber` with a `BOOL` for the
    // queue, a `UIAccessibilityPriority` string for the priority.
    let announcement = unsafe { NSAttributedString::new_with_attributes(&text, &attributes) };
    let argument: &AnyObject = announcement.as_ref();
    // SAFETY: the notification takes an `NSString` or an `NSAttributedString`
    // (`UIAccessibility.h`). iOS 16 has the constant.
    unsafe {
        UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, Some(argument));
    }
}
