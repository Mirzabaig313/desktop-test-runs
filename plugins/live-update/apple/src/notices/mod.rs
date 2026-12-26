//! The app's notification center: UserNotifications, declared by hand.
//!
//! The headers named here are those of the macOS 27.0 SDK; the UserNotifications ones are the same
//! files in the iOS 27.0 SDK.
//!
//! **Threads.** Every method runs on a `framebind-plugin` or `framebind-live-pace` thread, and
//! returns before the system answers. UserNotifications calls each completion block on a queue of
//! its own (observed on macOS 27.3; the header names no thread), so a block owns all it writes to
//! and nothing of the half's. The center's delegate is read and set on the main thread only, in a
//! block on the main operation queue that no thread waits for without a bound.
//!
//! **Texts.** The title and the body are copied into Foundation's strings, which the system copies
//! again. They are released as the post returns, and cannot be wiped.

mod delegate;

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{process, thread};

use block2::RcBlock;
use framebind_plugin_live_update::MAX_LIVE_UPDATES;
use framebind_text::unwind::drop_panic_payload;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSError, NSOperationQueue, NSString, ns_string,
};

use crate::notifier::{Center, Notice, NoticeId, PostAnswer, Posts};
use crate::wait::Done;

#[cfg(test)]
mod tests;

/// `UNAuthorizationOptionAlert` (`UNUserNotificationCenter.h:25`).
const OPTION_ALERT: usize = 1 << 2;
/// `UNNotificationInterruptionLevelPassive` (`UNNotificationContent.h:22`).
const LEVEL_PASSIVE: usize = 0;
/// `UNNotificationInterruptionLevelActive` (`UNNotificationContent.h:25`).
const LEVEL_ACTIVE: usize = 1;
/// `UNErrorCodeNotificationsNotAllowed` (`UNError.h:13`).
const NOT_ALLOWED: isize = 1;

/// The names of the notifications by slot, the same in every run of the app.
const NAMES: [&str; MAX_LIVE_UPDATES] = [
    "dev.framebind.live_update.0",
    "dev.framebind.live_update.1",
    "dev.framebind.live_update.2",
    "dev.framebind.live_update.3",
];

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {
    /// `UNError.h:10`.
    static UNErrorDomain: &'static NSString;
}

/// The posts of this process, which the one delegate asks about too.
static POSTS: LazyLock<Arc<Posts>> = LazyLock::new(|| Arc::new(Posts::new(run_number())));

pub(crate) fn posts() -> Arc<Posts> {
    Arc::clone(&POSTS)
}

/// A number for this run of the app: the time it is first asked for, in ms since 1970, and the
/// process id in the low 20 bits. A run before this one, and a second instance beside it, have
/// another. It fits a signed number, as Foundation reads it.
fn run_number() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let millis = now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0));
    ((millis << 20) | u64::from(process::id() & 0xf_ffff)) & (u64::MAX >> 1)
}

/// The key of a post's run in its notification's `userInfo`.
fn run_key() -> &'static NSString {
    ns_string!("dev.framebind.live_update.run")
}

/// The key of its number.
fn number_key() -> &'static NSString {
    ns_string!("dev.framebind.live_update.post")
}

/// The app's notification center, looked up for each use.
pub(crate) struct SystemCenter;

impl Center for SystemCenter {
    fn is_available(&self) -> bool {
        autoreleasepool(|_| NSBundle::mainBundle().bundleIdentifier().is_some())
    }

    fn read_status(&self, done: Done<isize>) {
        with_center(|center| {
            let done = Completion::new(done);
            let handler = RcBlock::new(move |settings: *mut AnyObject| {
                done.end_with(|| {
                    // SAFETY: the system hands over null or settings that live until the block
                    // returns, and the borrow ends in this closure.
                    let settings = unsafe { settings.as_ref() }?;
                    // SAFETY: the getter of an `NSInteger` enum (`UNNotificationSettings.h:12,60`).
                    Some(unsafe { msg_send![settings, authorizationStatus] })
                });
            });
            // SAFETY: `UNUserNotificationCenter.h:60`: a block that takes the settings. The center
            // copies it. It owns a `Completion` only, so any thread may run and drop it.
            unsafe { msg_send![center, getNotificationSettingsWithCompletionHandler: &*handler] }
        });
    }

    fn request_authorization(&self, done: Done<()>) {
        with_center(|center| {
            let done = Completion::new(done);
            // The answer is read from the settings; the error says no more than they do.
            let handler = RcBlock::new(move |_granted: Bool, _error: *mut NSError| {
                done.end_with(|| Some(()));
            });
            // SAFETY: `UNUserNotificationCenter.h:53`: an `NSUInteger` of options and a block that
            // takes a `BOOL` and a nullable error, copied and owned as in `read_status`.
            unsafe {
                msg_send![
                    center,
                    requestAuthorizationWithOptions: OPTION_ALERT,
                    completionHandler: &*handler
                ]
            }
        });
    }

    fn install_delegate(&self, done: Done<()>) {
        on_main(move || {
            with_center(delegate::install);
            done(());
        });
    }

    fn post(&self, notice: &Notice<'_>, done: Done<PostAnswer>) {
        with_center(|center| {
            let done = Completion::new(done);
            let handler = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: null or an error that lives until the block returns; the borrow ends in
                // this closure.
                done.end_with(|| Some(answer_of(unsafe { error.as_ref() })));
            });
            let request = request_of(notice);
            // SAFETY: `UNUserNotificationCenter.h:63`: a request and a block that takes a nullable
            // error, copied and owned as in `read_status`. The request is not changed after this.
            unsafe {
                msg_send![
                    center,
                    addNotificationRequest: &*request,
                    withCompletionHandler: &*handler
                ]
            }
        });
    }

    fn list(&self, done: Done<Vec<NoticeId>>) {
        with_center(|center| {
            let done = Completion::new(done);
            let handler = RcBlock::new(move |notifications: *mut NSArray<AnyObject>| {
                done.end_with(|| {
                    // SAFETY: null or an array that lives until the block returns; the borrow ends
                    // in this closure.
                    let notifications = unsafe { notifications.as_ref() }?;
                    let mut ids = Vec::new();
                    for at in 0..notifications.count() {
                        ids.extend(notice_id(&notifications.objectAtIndex(at)));
                    }
                    Some(ids)
                });
            });
            // SAFETY: `UNUserNotificationCenter.h:73`: a block that takes an array of
            // `UNNotification`, copied and owned as in `read_status`.
            unsafe { msg_send![center, getDeliveredNotificationsWithCompletionHandler: &*handler] }
        });
    }

    fn remove(&self, slots: &[usize]) {
        with_center(|center| {
            let names: Vec<_> = slots
                .iter()
                .filter_map(|slot| NAMES.get(*slot))
                .map(|name| NSString::from_str(name))
                .collect();
            let names = NSArray::from_retained_slice(&names);
            // SAFETY: `UNUserNotificationCenter.h:69,74`: both take an array of strings and return
            // nothing.
            unsafe {
                let () =
                    msg_send![center, removePendingNotificationRequestsWithIdentifiers: &*names];
                let () = msg_send![center, removeDeliveredNotificationsWithIdentifiers: &*names];
            }
        });
    }

    fn pause(&self, millis: u32) {
        thread::sleep(Duration::from_millis(millis.into()));
    }
}

/// The end of a call to the system, owned by the block the system calls once. A second call finds
/// nothing; a block that goes uncalled drops the end, which ends the wait.
struct Completion<T>(Cell<Option<Done<T>>>);

impl<T> Completion<T> {
    fn new(done: Done<T>) -> Completion<T> {
        Completion(Cell::new(Some(done)))
    }

    /// Ends the call with what `read` gives; with `None` the call ends unanswered.
    fn end_with(&self, read: impl FnOnce() -> Option<T>) {
        guarded(|| {
            let done = self.0.take();
            if let (Some(done), Some(value)) = (done, read()) {
                done(value);
            }
        });
    }
}

/// The end can be the last owner of the half's state, whose drop is foreign code to the block's.
impl<T> Drop for Completion<T> {
    fn drop(&mut self) {
        guarded(|| drop(self.0.take()));
    }
}

/// Runs `work` with the app's notification center, inside a pool that frees what it makes. Without
/// a bundle identifier it runs nothing: asking for the center then raises an exception that ends the
/// process.
fn with_center(work: impl FnOnce(&AnyObject)) {
    autoreleasepool(|_| {
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            return;
        }
        // SAFETY: the class method of `UNUserNotificationCenter.h:48`, which takes nothing.
        let center: Option<Retained<AnyObject>> =
            unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] };
        if let Some(center) = center {
            work(&center);
        }
    });
}

/// The request for `notice`, to deliver at once. A later show is passive: it is in the list, and
/// neither lights the screen nor plays a sound (`UNNotificationContent.h:21-22`).
fn request_of(notice: &Notice<'_>) -> Retained<AnyObject> {
    let level = if notice.is_first {
        LEVEL_ACTIVE
    } else {
        LEVEL_PASSIVE
    };
    let run = NSString::from_str(&notice.id.run.to_string());
    let number = NSString::from_str(&notice.id.number.to_string());
    let info = NSDictionary::from_slices(&[run_key(), number_key()], &[&*run, &*number]);
    let title = NSString::from_str(notice.title);
    let name = NSString::from_str(NAMES[notice.id.slot]);
    // SAFETY: `new` of a class whose `init` takes nothing; the setters of
    // `UNNotificationContent.h:107,125,128,143`, which copy a string, a dictionary of property list
    // values and an `NSUInteger` enum; and `UNNotificationRequest.h:28`, whose trigger may be null
    // and which copies the content.
    unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        let () = msg_send![&content, setTitle: &*title];
        if let Some(body) = notice.body {
            let () = msg_send![&content, setBody: &*NSString::from_str(body)];
        }
        let () = msg_send![&content, setUserInfo: &*info];
        let () = msg_send![&content, setInterruptionLevel: level];
        msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: &*name,
            content: &*content,
            trigger: None::<&AnyObject>
        ]
    }
}

/// What a post's completion says.
fn answer_of(error: Option<&NSError>) -> PostAnswer {
    let Some(error) = error else {
        return PostAnswer::Posted;
    };
    // SAFETY: a constant string of UserNotifications', which this crate links.
    let domain = unsafe { UNErrorDomain };
    if error.code() == NOT_ALLOWED && error.domain().isEqualToString(domain) {
        PostAnswer::NotAllowed
    } else {
        PostAnswer::Failed
    }
}

/// Which of this crate's notifications a `UNNotification` is; `None` for any other of the app's. One
/// with no numbers that read as ones has the run 0 and the number 0, which no post has.
fn notice_id(notification: &AnyObject) -> Option<NoticeId> {
    let request = request_in(notification)?;
    // SAFETY: the getter of `UNNotificationRequest.h:19`, a string.
    let name: Option<Retained<NSString>> = unsafe { msg_send![&request, identifier] };
    let name = name?;
    let is_name = |of: &&str| name.isEqualToString(&NSString::from_str(of));
    let slot = NAMES.iter().position(is_name)?;
    let content = content_in(&request);
    let number = |key| {
        content
            .as_deref()
            .and_then(|content| number_in(content, key))
    };
    Some(NoticeId {
        slot,
        run: number(run_key()).unwrap_or(0),
        number: number(number_key()).unwrap_or(0),
    })
}

// The headers call the objects these getters return non-null. A content with no text set returns
// null for one all the same (seen on macOS 27.3), so each is read as one that can be.

fn request_in(notification: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: the getter of `UNNotification.h:21`, an object.
    unsafe { msg_send![notification, request] }
}

fn content_in(request: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: the getter of `UNNotificationRequest.h:22`, an object.
    unsafe { msg_send![request, content] }
}

/// The number that `request_of` put under `key`.
fn number_in(content: &AnyObject, key: &NSString) -> Option<u64> {
    // SAFETY: the getter of `UNNotificationContent.h:66`, a dictionary, and `NSDictionary.h`'s
    // `objectForKey:`, which returns an object or null.
    let number: Option<Retained<AnyObject>> = unsafe {
        let info: Option<Retained<AnyObject>> = msg_send![content, userInfo];
        msg_send![&info?, objectForKey: key]
    };
    let number = number?.downcast::<NSString>().ok()?;
    // SAFETY: `NSString.h`'s getter of a `long long`, 0 for a text that is no number.
    let number: i64 = unsafe { msg_send![&number, longLongValue] };
    u64::try_from(number).ok()
}

/// Queues `work` for the main thread and returns. The queue runs its blocks one at a time
/// (`Foundation/NSOperation.h:604-609`).
fn on_main(work: impl FnOnce() + Send + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        guarded(|| {
            if let Some(work) = work.take() {
                work();
            }
        });
    });
    autoreleasepool(|_| {
        // SAFETY: the block must be sendable. It owns `work`, which is `Send`, and nothing else.
        // The queue calls it once, on the main thread, and only that call touches the cell; the
        // last of the two references, whichever thread lets go of it, drops what is left.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    });
}

/// Runs `body`, the code of a block or of the delegate, catching a panic so it never unwinds into
/// the platform's frames (guideline 53); `None` after a panic.
fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}
