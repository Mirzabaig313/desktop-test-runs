//! Records the library's notifications: this binary defines
//! `NSAccessibilityPostNotificationWithUserInfo` in place of AppKit.

use std::cell::{Cell, RefCell};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString};

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub name: String,
    pub about: usize,
    /// Text and priority.
    pub spoken: Option<(String, isize)>,
}

thread_local! {
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
    static ON_NOTICE: Cell<Option<fn()>> = const { Cell::new(None) };
}

pub fn take() -> Vec<Notice> {
    NOTICES.take()
}

pub fn take_named(name: &str) -> Vec<Notice> {
    take().into_iter().filter(|n| n.name == name).collect()
}

/// Runs at each notification, since AppKit may ask an element from inside one.
pub fn on_notice(act: Option<fn()>) {
    ON_NOTICE.set(act);
}

fn value<'a>(info: &'a NSDictionary<NSString, AnyObject>, key: &str) -> Option<&'a AnyObject> {
    let key = NSString::from_str(key);
    // SAFETY: `objectForKey:` of a live dictionary, which nothing changes while the answer is used.
    unsafe { msg_send![info, objectForKey: &*key] }
}

// SAFETY: the only definition of this name in the binary, with the signature of
// `NSAccessibility.h`. The library passes live objects.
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

pub fn address(object: &Retained<AnyObject>) -> usize {
    Retained::as_ptr(object).addr()
}
