//! What an iPhone's `UIApplication` gives: the page for the app's notifications in the settings, and
//! time to finish something once the app left the screen. UIKit, declared by hand; the header named
//! here is that of the iOS 27.0 SDK.

use std::cell::Cell;
use std::sync::Once;

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{NSBundle, NSString, ns_string};

use super::{Completion, OWNERS};
use crate::background::EndTask;
use crate::guard::guarded;
use crate::wait::Done;

// The shell links UIKit into every iPhone app.
#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    /// `UIApplication.h:621`, from iOS 15.4 on.
    static UIApplicationOpenNotificationSettingsURLString: &'static NSString;
    /// `UIApplication.h:552`.
    static UIApplicationWillEnterForegroundNotification: &'static NSString;
    /// `UIApplication.h:69`.
    static UIBackgroundTaskInvalid: usize;
}

/// The app; `None` before UIKit made it, and in an app extension, which has none and may not ask.
fn application() -> Option<Retained<AnyObject>> {
    let bundle = NSBundle::mainBundle();
    let declares_an_extension = bundle.objectForInfoDictionaryKey(ns_string!("NSExtension"));
    if declares_an_extension.is_some() {
        return None;
    }
    // SAFETY: the class method of `UIApplication.h:87`, an object or null. It reads one pointer
    // that UIKit sets at the launch, so any thread may ask; Swift alone keeps it to the main one.
    unsafe { msg_send![class!(UIApplication), sharedApplication] }
}

/// Has the system open the page, and tells `done` whether it did. Main thread.
pub(super) fn open_settings(done: Done<bool>) {
    autoreleasepool(|_| {
        let done = Completion::new(done);
        let handler = RcBlock::new(move |is_open: Bool| {
            done.end_with(|| Some(is_open.as_bool()));
        });
        let Some(app) = application() else { return };
        // SAFETY: a constant string of UIKit's, which the crate links, on an iOS that has it: the
        // framework's oldest is 16.0. `NSURL.h`'s `URLWithString:` takes a string and returns an
        // object or null. On the main thread, as `on_main` has it: `UIApplication.h:104`, which
        // takes a URL, a dictionary, empty here, and a block that takes a `BOOL`. It copies the
        // block, which owns a `Completion` only, so any thread may run and drop it.
        unsafe {
            let address = UIApplicationOpenNotificationSettingsURLString;
            let page: Option<Retained<AnyObject>> =
                msg_send![class!(NSURL), URLWithString: address];
            let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
            if let Some(page) = page {
                let () = msg_send![
                    &app,
                    openURL: &*page,
                    options: &*options,
                    completionHandler: &*handler
                ];
            }
        }
    });
}

/// How long the system still lets the app run in the background, in milliseconds: a very large
/// number while it is in front. Any thread (`UIApplication.h:139`: `NS_SWIFT_NONISOLATED`).
pub(super) fn background_time_left_ms() -> Option<u32> {
    let app = application()?;
    // SAFETY: the getter of `UIApplication.h:139`, an `NSTimeInterval`, which is a `double`.
    let seconds: f64 = unsafe { msg_send![&app, backgroundTimeRemaining] };
    // A cast of a float ends at the integer's bounds.
    Some((seconds * 1_000.0) as u32)
}

/// Has the notice center hear, for as long as the process lives, that the app comes back to the
/// front. Once.
fn follow_the_app() {
    static FOLLOWS: Once = Once::new();
    FOLLOWS.call_once(|| {
        let handler = RcBlock::new(|_notification: std::ptr::NonNull<AnyObject>| {
            guarded(|| OWNERS.background().came_to_front());
        });
        // SAFETY: `NSNotification.h`'s `defaultCenter`, and its
        // `addObserverForName:object:queue:usingBlock:`, which takes a name, here a constant of
        // UIKit's, no object, no queue, and a block that takes a notification, never null. It copies
        // the block, which holds nothing, and runs it on the thread that posts, the main one. The
        // center keeps the observer that it returns, which is never removed.
        let _observer: Retained<AnyObject> = unsafe {
            let center: Retained<AnyObject> =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            msg_send![
                &center,
                addObserverForName: UIApplicationWillEnterForegroundNotification,
                object: None::<&AnyObject>,
                queue: None::<&AnyObject>,
                usingBlock: &*handler
            ]
        };
    });
}

/// Has the system keep the app awake once it left the screen, until what this returns is called.
/// `None` when it does not, and in an app extension. The system calls `expired` on the main thread
/// when it takes the time back. Any thread (`UIApplication.h:142-143`: `NS_SWIFT_NONISOLATED`).
pub(super) fn begin_background_task(expired: Box<dyn FnOnce() + Send>) -> Option<EndTask> {
    autoreleasepool(|_| {
        let app = application()?;
        follow_the_app();
        let expired = Cell::new(Some(expired));
        let handler = RcBlock::new(move || {
            guarded(|| {
                if let Some(expired) = expired.take() {
                    expired();
                }
            });
        });
        // SAFETY: `UIApplication.h:142`: a string and a block that takes nothing. UIKit copies the
        // block and calls it at most once, on the main thread; it owns `expired`, which is `Send`,
        // and nothing else, so any thread may drop it. The identifier is an `NSUInteger`
        // (`UIApplication.h:68`).
        let task: usize = unsafe {
            msg_send![
                &app,
                beginBackgroundTaskWithName: ns_string!("dev.framebind.notices"),
                expirationHandler: &*handler
            ]
        };
        // SAFETY: a constant of UIKit's, which the crate links.
        if task == unsafe { UIBackgroundTaskInvalid } {
            return None;
        }
        let end: EndTask = Box::new(move || {
            autoreleasepool(|_| {
                if let Some(app) = application() {
                    // SAFETY: `UIApplication.h:143`: the identifier that the call above gave, ended
                    // once, since this is an `FnOnce`.
                    let () = unsafe { msg_send![&app, endBackgroundTask: task] };
                }
            });
        });
        Some(end)
    })
}
