//! The system's values: `sysctlbyname`, Foundation's process and bundle, and UserNotifications'
//! authorization calls, declared by hand.
//!
//! The headers named here are those of the macOS 27.0 SDK; `sys/sysctl.h`'s lines are the same in
//! the iOS 27.0 SDK, and the two of UserNotifications are the same files there.
//!
//! UserNotifications calls each completion handler once, on a queue of its own
//! (`UNUserNotificationCenter.h:53,60`). A handler owns the end of a channel and nothing of the
//! half's, so it may come after the call that waited gave up.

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

/// The longest text read from the kernel, in bytes with its final zero: four times what the
/// reply keeps. A longer one reads as none.
const MAX_KERNEL_TEXT_BYTES: usize = 1_024;

/// The longest a call waits for the notification settings, in milliseconds; the system answers
/// from a service of its own. With none in that time the call answers `PluginError::Missing`.
const MAX_SETTINGS_WAIT_MS: u32 = 2_000;

/// `UNAuthorizationOptionAlert` (`UserNotifications/UNUserNotificationCenter.h:25`).
const OPTION_ALERT: usize = 1 << 2;

// In libSystem, which every program links.
unsafe extern "C" {
    /// `sys/sysctl.h:804-805`: 0 on success.
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_len: *mut usize,
        new: *const c_void,
        new_len: usize,
    ) -> c_int;
}

// Nothing is called by symbol; the line loads the class.
#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// The system the app runs on.
pub(crate) struct AppleSystem;

impl System for AppleSystem {
    fn kernel_text(&self, name: &CStr) -> Option<String> {
        let mut text = [0_u8; MAX_KERNEL_TEXT_BYTES];
        let mut len = text.len();
        // SAFETY: a C string, a buffer with its length, which the call lowers to what it wrote,
        // and no new value. A text that does not fit is an error.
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
            // The answer is read from the settings; the error says no more than they do.
            let handler = RcBlock::new(move |_granted: Bool, _error: *mut AnyObject| {
                tell(&answered_to, || Some(()));
            });
            // SAFETY: `UNUserNotificationCenter.h:53`: an `NSUInteger` of options and a block that
            // takes a `BOOL` and a nullable error. The center copies the block, which owns a
            // channel's sender only, so any thread may run and drop it.
            unsafe {
                msg_send![
                    &center,
                    requestAuthorizationWithOptions: OPTION_ALERT,
                    completionHandler: &*handler
                ]
            }
        });
        // An error: the handler is gone with no answer, or there was no center to ask.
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
            // SAFETY: `UNUserNotificationCenter.h:60`: a block that takes the settings, copied and
            // owned as in `ask_for_notifications`.
            unsafe { msg_send![&center, getNotificationSettingsWithCompletionHandler: &*handler] }
        });
        wait_for(&status)
    }
}

/// The text of a string of Foundation's; `None` for one with no UTF-8 form (half of a surrogate
/// pair), for which `objc2`'s own conversion reads a null pointer.
fn text_of(string: &NSString) -> Option<String> {
    autoreleasepool(|_| {
        // SAFETY: `UTF8String` takes nothing and returns a nullable C string
        // (`Foundation/NSString.h:655`).
        let text: *const c_char = unsafe { msg_send![string, UTF8String] };
        if text.is_null() {
            return None;
        }
        // SAFETY: not null, so a C string that ends in a zero and lives as long as the string or
        // this closure's pool; it is copied before either ends.
        let text = unsafe { CStr::from_ptr(text) };
        text.to_str().ok().map(str::to_owned)
    })
}

/// The app's notification center; `None` in a program with no bundle identifier, where asking for
/// it raises an exception that ends the process.
fn notification_center() -> Option<Retained<AnyObject>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    // SAFETY: the class method of `UNUserNotificationCenter.h:48`, which takes nothing.
    unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] }
}

/// The status in the settings a handler was called with.
fn status_of(settings: *mut AnyObject) -> Option<isize> {
    // SAFETY: the system hands over null or settings that live until the handler returns, and the
    // borrow ends in this function.
    let settings = unsafe { settings.as_ref() }?;
    // SAFETY: the getter of an `NSInteger` enum (`UNNotificationSettings.h:12,60`).
    Some(unsafe { msg_send![settings, authorizationStatus] })
}

/// Sends what `read` gives, catching a panic so it never unwinds into the platform's frames
/// (guideline 53).
fn tell<T>(to: &SyncSender<T>, read: impl FnOnce() -> Option<T>) {
    let told = catch_unwind(AssertUnwindSafe(|| {
        if let Some(value) = read() {
            // The wait may have given up.
            let _ = to.try_send(value);
        }
    }));
    if let Err(payload) = told {
        drop_panic_payload(payload);
    }
}

/// The value a handler sent, within the wait's bound; `None` at once when the handler is gone with
/// none.
fn wait_for<T>(from: &Receiver<T>) -> Option<T> {
    from.recv_timeout(Duration::from_millis(MAX_SETTINGS_WAIT_MS.into()))
        .ok()
}
