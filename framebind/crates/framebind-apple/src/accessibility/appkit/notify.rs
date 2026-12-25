//! Telling the assistive technologies what one update changed: the layout, the keyboard focus,
//! controls with a new value, the texts to speak, and the elements that are gone.
//!
//! The layout is posted about the window, which AppKit's own apps do: the host view is no
//! element. An announcement is posted about the application object, as
//! `NSAccessibilityConstants.h` asks. The caller posts after its guard of the host is gone, and
//! no borrow of the shared state is held here while a notification is posted: AppKit may ask an
//! element at once.

use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString};

use super::container::{AppKitShared, element_for, view_of};
use super::element::Element;
use super::system::{application, post_notification};
use crate::accessibility::mapping::Priority;
use crate::accessibility::{Layout, Posting, Target};

/// The notifications, as `NSAccessibilityConstants.h` has them.
pub(super) const LAYOUT_CHANGED: &str = "AXLayoutChanged";
pub(super) const FOCUS_CHANGED: &str = "AXFocusedUIElementChanged";
pub(super) const VALUE_CHANGED: &str = "AXValueChanged";
pub(super) const DESTROYED: &str = "AXUIElementDestroyed";
pub(super) const ANNOUNCEMENT: &str = "AXAnnouncementRequested";
/// An announcement's keys: its text, and an `NSAccessibilityPriorityLevel`.
pub(super) const ANNOUNCEMENT_KEY: &str = "AXAnnouncementKey";
pub(super) const PRIORITY_KEY: &str = "AXPriorityKey";

/// `NSAccessibilityPriorityMedium` and `NSAccessibilityPriorityHigh`
/// (`NSAccessibilityConstants.h`).
const PRIORITY_MEDIUM: isize = 50;
const PRIORITY_HIGH: isize = 90;

/// Posts `posting`: that elements moved, where the focus went, each new value, then the
/// announcements in order. Off the main thread it posts nothing. With the view in no window
/// nothing is posted about the window, while the focus moves to elements, the new values and the
/// announcements, which go to the application object, are still posted.
pub(super) fn post(shared: &Rc<AppKitShared>, posting: &Posting) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let plan = posting.plan();
    let window = view_of(shared).and_then(|view| view.window());
    if plan.elements_moved()
        && let Some(window) = &window
    {
        tell(window, LAYOUT_CHANGED);
    }
    let focus = match posting.layout() {
        Layout::None | Layout::Changed => None,
        Layout::Focus(Target::View) => window.clone(),
        Layout::Focus(Target::Element(node)) => {
            element_for(mtm, shared, node).map(Element::into_object)
        }
    };
    if let Some(focus) = focus {
        tell(&focus, FOCUS_CHANGED);
    }
    for &node in plan.values() {
        if let Some(element) = element_for(mtm, shared, node) {
            tell(&Element::into_object(element), VALUE_CHANGED);
        }
    }
    let app = (!plan.announcements().is_empty())
        .then(|| application(mtm))
        .flatten();
    for announcement in plan.announcements() {
        if let Some(app) = &app {
            announce(app, announcement.text(), announcement.priority());
        }
    }
}

/// Tells that `element` is gone, as AppKit asks of an object that posts notifications
/// (`NSAccessibility.h`).
pub(super) fn gone(element: Retained<Element>) {
    if MainThreadMarker::new().is_some() {
        tell(&Element::into_object(element), DESTROYED);
    }
}

fn tell(object: &AnyObject, name: &str) {
    // SAFETY: no user info.
    unsafe { post_notification(object, name, None) };
}

/// Speaks `text`: a polite one when VoiceOver has finished what it says, an assertive one at once.
fn announce(app: &AnyObject, text: &str, priority: Priority) {
    let text = NSString::from_str(text);
    let level = NSNumber::new_isize(match priority {
        Priority::Low => PRIORITY_MEDIUM,
        Priority::High => PRIORITY_HIGH,
    });
    let (text_key, level_key) = (
        NSString::from_str(ANNOUNCEMENT_KEY),
        NSString::from_str(PRIORITY_KEY),
    );
    let info = NSDictionary::<NSString, AnyObject>::from_slices(
        &[&*text_key, &*level_key],
        &[text.as_ref(), level.as_ref()],
    );
    // SAFETY: the announcement's two keys, with the types `NSAccessibilityConstants.h` documents: a
    // string, and a number that holds an `NSAccessibilityPriorityLevel`.
    unsafe { post_notification(app, ANNOUNCEMENT, Some(&info)) };
}
