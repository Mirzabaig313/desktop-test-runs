//! The notifications the library posts, recorded on the way: this binary defines
//! `NSAccessibilityPostNotificationWithUserInfo`, so the library's calls reach it and not AppKit's.

use std::cell::{Cell, RefCell};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString};

/// One notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub name: String,
    /// The address of the object it is about.
    pub about: usize,
    /// An announcement's text and priority.
    pub spoken: Option<(String, isize)>,
}

thread_local! {
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
    static ON_NOTICE: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// The notifications so far, and forgets them.
pub fn take() -> Vec<Notice> {
    NOTICES.take()
}

/// The notifications so far named `name`, and forgets all.
pub fn take_named(name: &str) -> Vec<Notice> {
    take().into_iter().filter(|n| n.name == name).collect()
}

/// What runs at each notification, as AppKit may ask an element or the view while one is posted.
pub fn on_notice(act: Option<fn()>) {
    ON_NOTICE.set(act);
}

fn value<'a>(info: &'a NSDictionary<NSString, AnyObject>, key: &str) -> Option<&'a AnyObject> {
    let key = NSString::from_str(key);
    // SAFETY: `objectForKey:` of a live dictionary with a string; the answer lives as long as the
    // dictionary, which nothing changes here.
    unsafe { msg_send![info, objectForKey: &*key] }
}

// SAFETY: the one definition of this name in the binary, with the signature `NSAccessibility.h`
// declares. The library gives it live objects for the call.
#[unsafe(no_mangle)]
extern "C" fn NSAccessibilityPostNotificationWithUserInfo(
    element: &AnyObject,
    name: &NSString,
    info: Option<&NSDictionary<NSString, AnyObject>>,
) {
    let spoken = info.and_then(|info| {
        let text = value(info, "AXAnnouncementKey")?.downcast_ref::<NSString>()?;
        let level = value(info, "AXPriorityKey")?.downcast_ref::<NSNumber>()?;
        Some((text.to_string(), level.as_isize()))
    });
    NOTICES.with_borrow_mut(|notices| {
        notices.push(Notice {
            name: name.to_string(),
            about: std::ptr::from_ref(element).addr(),
            spoken,
        });
    });
    if let Some(act) = ON_NOTICE.get() {
        act();
    }
}

/// The address a notice names an element by.
pub fn address(object: &Retained<AnyObject>) -> usize {
    Retained::as_ptr(object).addr()
}
