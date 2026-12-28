//! The system's values, from `sysctlbyname`, Foundation, and UserNotifications' authorization
//! calls, which are declared by hand.
//!
//! UserNotifications calls each completion handler once, on a queue of its own. A handler owns only
//! the sending end of a channel, so it may run after the waiting call gave up.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use block2::RcBlock;
use framebind_text::unwind::drop_panic_payload;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{NSBundle, NSProcessInfo, NSString, ns_string};

use crate::source::System;

#[cfg(test)]
mod tests;

/// With the final zero. A longer text reads as none.
const MAX_KERNEL_TEXT_BYTES: usize = 1_024;

/// The longest a call waits for the notification settings, which come from another process. After
/// it the call answers `PluginError::Missing`.
const MAX_SETTINGS_WAIT_MS: u32 = 2_000;

/// `UNAuthorizationOptionAlert`.
const OPTION_ALERT: usize = 1 << 2;

unsafe extern "C" {
    /// Returns 0 on success (`sys/sysctl.h`).
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_len: *mut usize,
        new: *const c_void,
        new_len: usize,
    ) -> c_int;
}

// Nothing is called by symbol. The line loads the class.
#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

pub(crate) struct AppleSystem;

impl System for AppleSystem {
    fn kernel_text(&self, name: &CStr) -> Option<String> {
        let mut text = [0_u8; MAX_KERNEL_TEXT_BYTES];
        let mut len = text.len();
        // SAFETY: `name` is a C string, and `text` is a live buffer of `len` bytes. The call writes
        // at most that many, sets `len` to what it wrote, and fails for a longer text. No new value
        // is given.
        let result = unsafe {
            sysctlbyname(
                name.as_ptr(),
                text.as_mut_ptr().cast::<c_void>(),
                &raw mut len,
                ptr::null(),
                0,
            )
        };
        if result != 0 {
            return None;
        }
        let text = CStr::from_bytes_until_nul(text.get(..len)?).ok()?;
        let text = text.to_str().ok()?;
        (!text.is_empty()).then(|| text.to_owned())
    }

    fn os_version(&self) -> [isize; 3] {
        let version = autoreleasepool(|_| NSProcessInfo::processInfo().operatingSystemVersion());
        [
            version.majorVersion,
            version.minorVersion,
            version.patchVersion,
        ]
    }

    fn app_version(&self) -> Option<String> {
        autoreleasepool(|_| {
            let key = ns_string!("CFBundleShortVersionString");
            let value = NSBundle::mainBundle().objectForInfoDictionaryKey(key)?;
            let text = value.downcast::<NSString>().ok()?;
            text_of(&text)
        })
    }

    fn ask_for_notifications(&self) {
        let (answered_to, answered) = sync_channel(1);
        autoreleasepool(|_| {
            let Some(center) = notification_center() else {
                return;
            };
            // The answer is read from the settings afterwards.
            let handler = RcBlock::new(move |_granted: Bool, _error: *mut AnyObject| {
                tell(&answered_to, || Some(()));
            });
            // SAFETY: the method takes an `NSUInteger` of options and a block that takes a `BOOL`
            // and a nullable error (`UNUserNotificationCenter.h`). The center copies the block,
            // which owns only a channel's sender, so any thread may run and drop it.
            unsafe {
                msg_send![
                    &center,
                    requestAuthorizationWithOptions: OPTION_ALERT,
                    completionHandler: &*handler
                ]
            }
        });
        // An error means that the handler went away without an answer, or there was no center to
        // ask.
        let _ = answered.recv();
    }

    fn authorization_status(&self) -> Option<isize> {
        let (status_to, status) = sync_channel(1);
        autoreleasepool(|_| {
            let Some(center) = notification_center() else {
                return;
            };
            let handler = RcBlock::new(move |settings: *mut AnyObject| {
                tell(&status_to, || status_of(settings));
            });
            // SAFETY: the method takes a block that takes the settings
            // (`UNUserNotificationCenter.h`). The block is copied and owned as in
            // `ask_for_notifications`.
            unsafe { msg_send![&center, getNotificationSettingsWithCompletionHandler: &*handler] }
        });
        wait_for(&status)
    }
}

/// `None` for a string with no UTF-8 form (half of a surrogate pair). `objc2`'s own conversion
/// would read a null pointer there.
fn text_of(string: &NSString) -> Option<String> {
    autoreleasepool(|_| {
        // SAFETY: `UTF8String` takes nothing and returns a nullable C string.
        let text: *const c_char = unsafe { msg_send![string, UTF8String] };
        if text.is_null() {
            return None;
        }
        // SAFETY: not null, so a C string that lives as long as the string or this pool. It is
        // copied before either ends.
        let text = unsafe { CStr::from_ptr(text) };
        text.to_str().ok().map(str::to_owned)
    })
}

/// `None` in a program with no bundle identifier, where asking for the center raises an exception
/// that ends the process.
fn notification_center() -> Option<Retained<AnyObject>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    // SAFETY: a class method that takes nothing and returns an object
    // (`UNUserNotificationCenter.h`).
    unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] }
}

fn status_of(settings: *mut AnyObject) -> Option<isize> {
    // SAFETY: the system hands over null or settings that live until the handler returns, and the
    // borrow ends in this function.
    let settings = unsafe { settings.as_ref() }?;
    // SAFETY: the getter of an `NSInteger` enum (`UNNotificationSettings.h`).
    Some(unsafe { msg_send![settings, authorizationStatus] })
}

/// Sends what `read` gives. A panic is caught, as it must not unwind into the platform's frames.
fn tell<T>(to: &SyncSender<T>, read: impl FnOnce() -> Option<T>) {
    let told = catch_unwind(AssertUnwindSafe(|| {
        if let Some(value) = read() {
            // The waiting call may have given up.
            let _ = to.try_send(value);
        }
    }));
    if let Err(payload) = told {
        drop_panic_payload(payload);
    }
}

/// The value a handler sent. `None` after the longest wait, or at once when the handler is gone.
fn wait_for<T>(from: &Receiver<T>) -> Option<T> {
    from.recv_timeout(Duration::from_millis(MAX_SETTINGS_WAIT_MS.into()))
        .ok()
}
