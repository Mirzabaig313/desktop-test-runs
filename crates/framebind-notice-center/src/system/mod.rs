//! The app's notification center: UserNotifications, declared by hand, and the page for an app's
//! notifications in an iPhone's settings.
//!
//! The headers named here are those of the macOS 27.0 SDK; the UserNotifications ones are the same
//! files in the iOS 27.0 SDK.
//!
//! **Threads.** Every method but `pause` returns before the system answers, and may run on any
//! thread: a half's own, or the main one, on which a half that starts can claim the delegate. The
//! callers of `pause`, and of the waits for the answers, assert that they are off the main thread.
//! UserNotifications calls each completion block on a queue of
//! its own (observed on macOS 27.3; the header names no thread), so a block owns all it writes to
//! and borrows nothing of the half's. The center's delegate is read and set on the main thread
//! only: at once when the call is made there, and else in a block on the main operation queue, for
//! which no thread waits without a bound.
//!
//! **Texts.** The title and the body are copied into Foundation's strings, which the system copies
//! again. They are released as the post returns, and cannot be wiped.

#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
mod application;
mod delegate;

use std::cell::Cell;
use std::num::NonZeroU32;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use block2::{Block, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSOperationQueue, NSString};

use crate::background::EndTask;
use crate::guard::guarded;
use crate::names::Names;
use crate::notices::{Center, Kind, NoticeId, Post, PostAnswer, Scope};
use crate::owners::{Delivered, Owners, claim_delegate, notice_id};
use crate::wait::Done;

#[cfg(test)]
mod tests;

/// `UNAuthorizationOptionSound` (`UNUserNotificationCenter.h:24`).
const OPTION_SOUND: usize = 1 << 1;
/// `UNAuthorizationOptionAlert` (`UNUserNotificationCenter.h:25`).
const OPTION_ALERT: usize = 1 << 2;
/// `UNNotificationInterruptionLevelPassive` (`UNNotificationContent.h:22`).
const LEVEL_PASSIVE: usize = 0;
/// `UNNotificationInterruptionLevelActive` (`UNNotificationContent.h:25`).
const LEVEL_ACTIVE: usize = 1;
/// `UNErrorCodeNotificationsNotAllowed` (`UNError.h:13`).
const NOT_ALLOWED: isize = 1;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {
    /// `UNError.h:10`.
    static UNErrorDomain: &'static NSString;
}

/// The plugins of this process that post, which the one delegate asks.
static OWNERS: Owners = Owners::new();

// In libSystem, which every program links.
unsafe extern "C" {
    /// `dispatch/time.h:110`: `delta` nanoseconds after `when`; 0 is now (`:79`).
    safe fn dispatch_time(when: u64, delta: i64) -> u64;
    /// `dispatch/queue.h:701`: the shared queue for work of this class; the flags are 0.
    safe fn dispatch_get_global_queue(class: isize, flags: usize) -> *mut AnyObject;
    /// `dispatch/queue.h:1278-1279`: copies the block, and calls it once.
    fn dispatch_after(when: u64, queue: *mut AnyObject, block: &Block<dyn Fn()>);
}

/// `QOS_CLASS_USER_INITIATED` (`sys/qos.h:133-134`): what a removal belongs to that the user waits for.
const CLASS_USER_INITIATED: isize = 0x19;

/// The app's notification center, looked up for each use, for the notifications of these names.
pub(crate) struct SystemCenter(pub(crate) Names);

impl Center for SystemCenter {
    fn owners(&self) -> &Owners {
        &OWNERS
    }

    fn is_main_thread(&self) -> bool {
        MainThreadMarker::new().is_some()
    }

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

    fn request_authorization(&self, with_sound: bool, done: Done<()>) {
        let options = options_asked(with_sound);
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
                    requestAuthorizationWithOptions: options,
                    completionHandler: &*handler
                ]
            }
        });
    }

    fn install_delegate(&self, done: Done<bool>) {
        on_main(move || {
            let mut is_ours = false;
            with_center(|center| is_ours = claim_delegate(&delegate::Place(center)));
            done(is_ours);
        });
    }

    fn post(&self, post: &Post<'_>, done: Done<PostAnswer>) {
        with_center(|center| {
            let done = Completion::new(done);
            let handler = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: null or an error that lives until the block returns; the borrow ends in
                // this closure.
                done.end_with(|| Some(answer_of(unsafe { error.as_ref() })));
            });
            let Some(request) = request_of(&self.0, post) else {
                return;
            };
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
        let names = self.0;
        with_center(|center| {
            let handler = list_handler(names, done, Seen::of);
            // SAFETY: `UNUserNotificationCenter.h:73`: a block that takes an array of
            // `UNNotification`. The center copies it. It owns a `Completion`, the plugin's `Names`
            // and a function, which are plain data, so any thread may run and drop it.
            unsafe { msg_send![center, getDeliveredNotificationsWithCompletionHandler: &*handler] }
        });
    }

    fn list_scheduled(&self, done: Done<Vec<NoticeId>>) {
        let names = self.0;
        let done = Box::new(|ids| done(only_scheduled(ids)));
        with_center(|center| {
            let handler = list_handler(names, done, |request| Seen::of_request(Some(request)));
            // SAFETY: `UNUserNotificationCenter.h:66`: a block that takes an array of
            // `UNNotificationRequest`, copied and owned as in `list`.
            unsafe {
                msg_send![center, getPendingNotificationRequestsWithCompletionHandler: &*handler]
            }
        });
    }

    fn remove(&self, slots: &[usize], scope: Scope) {
        with_center(|center| remove_from(center, &self.0, slots, scope));
    }

    fn open_settings(&self, done: Done<bool>) {
        #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
        on_main(move || application::open_settings(done));
        // The Mac and Mac Catalyst have no address for such a page.
        #[cfg(not(all(target_os = "ios", not(target_abi = "macabi"))))]
        done(false);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wall_now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn background_time_left_ms(&self) -> Option<u32> {
        #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
        return application::background_time_left_ms();
        #[cfg(not(all(target_os = "ios", not(target_abi = "macabi"))))]
        None
    }

    fn after(&self, millis: u32, work: Box<dyn FnOnce() + Send>) {
        run_after(millis, work);
    }

    fn begin_background_task(&self, expired: Box<dyn FnOnce() + Send>) -> Option<EndTask> {
        #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
        return application::begin_background_task(expired);
        // A Mac suspends no app that left the front.
        #[cfg(not(all(target_os = "ios", not(target_abi = "macabi"))))]
        {
            drop(expired);
            None
        }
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
/// a bundle identifier it runs nothing: asking for the center then raises an exception that ends
/// the process.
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

/// What the user is asked for.
fn options_asked(with_sound: bool) -> usize {
    OPTION_ALERT | if with_sound { OPTION_SOUND } else { 0 }
}

/// Of those that the system says are pending, the ones that wait for their time. One with no trigger
/// is on its way to the screen, and no removal of the scheduled ones reaches it.
fn only_scheduled(mut pending: Vec<NoticeId>) -> Vec<NoticeId> {
    pending.retain(|id| id.kind == Kind::Scheduled);
    pending
}

/// The block that a list of the system's is handed to. It gives `done` the notifications of `names`
/// among them, each read with `see`.
fn list_handler(
    names: Names,
    done: Done<Vec<NoticeId>>,
    see: fn(&AnyObject) -> Seen,
) -> RcBlock<dyn Fn(*mut NSArray<AnyObject>)> {
    let done = Completion::new(done);
    RcBlock::new(move |listed: *mut NSArray<AnyObject>| {
        done.end_with(|| {
            // SAFETY: null or an array that lives until the block returns; the borrow ends in this
            // closure.
            let listed = unsafe { listed.as_ref() }?;
            let at = 0..listed.count();
            let ids = at.filter_map(|at| notice_id(&names, &see(&listed.objectAtIndex(at))));
            Some(ids.collect())
        });
    })
}

/// Has `center` remove the notifications of `slots` under their `names`: those that wait to be
/// delivered, and those in the list, as `scope` says.
fn remove_from(center: &AnyObject, names: &Names, slots: &[usize], scope: Scope) {
    let names: Vec<_> = slots
        .iter()
        .filter_map(|slot| names.name(*slot))
        .map(|name| NSString::from_str(&name))
        .collect();
    let names = NSArray::from_retained_slice(&names);
    // SAFETY: `UNUserNotificationCenter.h:69,74`: both take an array of strings, which they copy,
    // and return nothing.
    unsafe {
        if scope != Scope::Shown {
            let () = msg_send![center, removePendingNotificationRequestsWithIdentifiers: &*names];
        }
        if scope != Scope::Scheduled {
            let () = msg_send![center, removeDeliveredNotificationsWithIdentifiers: &*names];
        }
    }
}

/// The request for `post` under its name of `names`; `None` when it has no name there. One that
/// raises no banner is passive: it is in the list, and neither lights the screen nor plays a sound
/// (`UNNotificationContent.h:21-22`).
fn request_of(names: &Names, post: &Post<'_>) -> Option<Retained<AnyObject>> {
    let name = NSString::from_str(&names.name(post.id.slot)?);
    let level = if post.raises_banner() {
        LEVEL_ACTIVE
    } else {
        LEVEL_PASSIVE
    };
    let info = info_of(names, post);
    let title = NSString::from_str(post.notice.title);
    let trigger = post.after_ms.map(trigger_after);
    // SAFETY: `new` of a class whose `init` takes nothing; the setters of
    // `UNNotificationContent.h:107,116,122,125,128,143`, which copy a string, a sound, a dictionary
    // of property list values and an `NSUInteger` enum; the class property of
    // `UNNotificationSound.h:18`, an object; and `UNNotificationRequest.h:28`, whose trigger may be
    // null and which copies the content.
    unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        let () = msg_send![&content, setTitle: &*title];
        if let Some(body) = post.notice.text {
            let () = msg_send![&content, setBody: &*NSString::from_str(body)];
        }
        if let Some(thread) = post.notice.thread {
            let thread = NSString::from_str(&names.thread(thread));
            let () = msg_send![&content, setThreadIdentifier: &*thread];
        }
        if post.has_sound() {
            let sound: Option<Retained<AnyObject>> =
                msg_send![class!(UNNotificationSound), defaultSound];
            let () = msg_send![&content, setSound: sound.as_deref()];
        }
        let () = msg_send![&content, setUserInfo: &*info];
        let () = msg_send![&content, setInterruptionLevel: level];
        Some(msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: &*name,
            content: &*content,
            trigger: trigger.as_deref()
        ])
    }
}

/// What a notification carries besides its texts: the numbers of its run, of its post and of its
/// place, and of a scheduled one its time, as decimal text.
fn info_of(names: &Names, post: &Post<'_>) -> Retained<NSDictionary<NSString, NSString>> {
    let place = post.notice.place;
    let due = post.after_ms.map(|after_ms| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0));
        now + u64::from(after_ms.get())
    });
    let numbers = [
        due.map(|due| (names.due_key(), due)),
        Some((names.run_key(), post.id.run)),
        Some((names.number_key(), post.id.number)),
        place.map(|place| (names.place_key(), place.into())),
    ];
    let numbers = numbers.into_iter().flatten();
    let (keys, values): (Vec<_>, Vec<_>) = numbers
        .map(|(key, number)| {
            let value = NSString::from_str(&number.to_string());
            (NSString::from_str(&key), value)
        })
        .unzip();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&NSString> = values.iter().map(|value| &**value).collect();
    NSDictionary::from_slices(&keys, &values)
}

/// The trigger of a notification that is delivered once, in `after_ms`.
fn trigger_after(after_ms: NonZeroU32) -> Retained<AnyObject> {
    let seconds = f64::from(after_ms.get()) / 1_000.0;
    // SAFETY: `UNNotificationTrigger.h:35`: an `NSTimeInterval`, which is a double and has to be
    // above 0, as this one is, and a `BOOL`; it returns an object.
    unsafe {
        msg_send![
            class!(UNTimeIntervalNotificationTrigger),
            triggerWithTimeInterval: seconds,
            repeats: Bool::NO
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

/// A `UNNotification` or a `UNNotificationRequest`, read as far as this crate asks.
struct Seen {
    name: Option<Retained<NSString>>,
    content: Option<Retained<AnyObject>>,
    is_scheduled: bool,
}

impl Seen {
    fn of(notification: &AnyObject) -> Seen {
        Seen::of_request(request_in(notification).as_deref())
    }

    fn of_request(request: Option<&AnyObject>) -> Seen {
        Seen {
            // SAFETY: the getter of `UNNotificationRequest.h:19`, a string.
            name: request.and_then(|request| unsafe { msg_send![request, identifier] }),
            content: request.and_then(content_in),
            is_scheduled: request.and_then(trigger_in).is_some(),
        }
    }
}

impl Delivered for Seen {
    /// Compared as Foundation's strings: an app's own identifier can be one that Rust has no string
    /// for.
    fn is_named(&self, name: &str) -> bool {
        let own = self.name.as_ref();
        own.is_some_and(|own| own.isEqualToString(&NSString::from_str(name)))
    }

    fn number(&self, key: &str) -> Option<u64> {
        number_in(self.content.as_deref()?, &NSString::from_str(key))
    }

    fn is_active(&self) -> bool {
        // SAFETY: the getter of `UNNotificationContent.h:81`, an `NSUInteger` enum.
        let level = |content| -> usize { unsafe { msg_send![content, interruptionLevel] } };
        self.content.as_deref().map(level) == Some(LEVEL_ACTIVE)
    }

    fn is_scheduled(&self) -> bool {
        self.is_scheduled
    }

    /// The clock can have been set since, so it is as good as that.
    fn due(&self, key: &str) -> Option<Instant> {
        let due = Duration::from_millis(self.number(key)?);
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let now = Instant::now();
        match due.checked_sub(since_1970) {
            Some(left) => now.checked_add(left),
            None => now.checked_sub(since_1970 - due),
        }
    }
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

/// What made it be delivered later; `None` for one that was delivered at once.
fn trigger_in(request: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: the getter of `UNNotificationRequest.h:25`, an object or null.
    unsafe { msg_send![request, trigger] }
}

/// The number that `info_of` put under `key`; `None` for anything it does not write, so a text that
/// only starts with a number, or has a sign or a zero ahead of it, is none.
fn number_in(content: &AnyObject, key: &NSString) -> Option<u64> {
    // SAFETY: the getter of `UNNotificationContent.h:66`, a dictionary, and `NSDictionary.h`'s
    // `objectForKey:`, which returns an object or null.
    let number: Option<Retained<AnyObject>> = unsafe {
        let info: Option<Retained<AnyObject>> = msg_send![content, userInfo];
        msg_send![&info?, objectForKey: key]
    };
    let number = number?.downcast::<NSString>().ok()?;
    // SAFETY: `NSString.h`'s getter of a `long long`, 0 for a text that is no number.
    let read: i64 = unsafe { msg_send![&number, longLongValue] };
    let read = u64::try_from(read).ok()?;
    let is_whole = number.isEqualToString(&NSString::from_str(&read.to_string()));
    is_whole.then_some(read)
}

/// Runs `work` now on the main thread. From any other thread it queues it for the main one and
/// returns. The queue runs its blocks one at a time (`Foundation/NSOperation.h:604-609`).
fn on_main(work: impl FnOnce() + Send + 'static) {
    if MainThreadMarker::new().is_some() {
        guarded(work);
        return;
    }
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

/// Runs `work` once, `millis` from now, on a queue of the system's.
fn run_after(millis: u32, work: Box<dyn FnOnce() + Send>) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        guarded(|| {
            if let Some(work) = work.take() {
                work();
            }
        });
    });
    let when = dispatch_time(0, i64::from(millis) * 1_000_000);
    let queue = dispatch_get_global_queue(CLASS_USER_INITIATED, 0);
    // SAFETY: the queue is one of the system's, which live as long as the process. The block takes
    // and returns nothing. It owns `work`, which is `Send`, and nothing else. The queue calls it
    // once, and only that call touches the cell; whichever thread lets go of it last drops what is
    // left.
    unsafe { dispatch_after(when, queue, &block) };
}
