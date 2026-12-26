//! The notification center's delegate, for an app that has none.
//!
//! The center has one delegate, which it holds weakly (`UNUserNotificationCenter.h:42`), so the main
//! thread keeps this one for the life of the process. It has no state of its own: it asks the posts
//! of the process.

use std::cell::OnceCell;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send};

use super::{LEVEL_ACTIVE, POSTS, content_in, guarded, notice_id, request_in};
use crate::notifier::{Posts, presentation};

thread_local! {
    /// The main thread's, the one thread that sets a delegate.
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and `Delegate` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindLiveUpdateDelegate"]
    /// Shows this crate's notifications while the app is in front, and no others.
    pub(super) struct Delegate;

    /// Two of `UNUserNotificationCenterDelegate`'s methods, which are all optional. The center asks
    /// for each by its selector. They have no state and may run on any thread.
    impl Delegate {
        /// `UNUserNotificationCenter.h:97`; the block takes an `NSUInteger` of options.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &AnyObject,
            notification: &AnyObject,
            completion: &DynBlock<dyn Fn(usize)>,
        ) {
            let options = guarded(|| options_for(&POSTS, notification));
            completion.call((options.unwrap_or(0),));
        }

        /// `UNUserNotificationCenter.h:100`: a tap opens the app and tells it nothing.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &AnyObject,
            _response: &AnyObject,
            completion: &DynBlock<dyn Fn()>,
        ) {
            completion.call(());
        }
    }
);

/// Sets the delegate of `center` when it has none. Main thread.
pub(super) fn install(center: &AnyObject) {
    // SAFETY: the getter of `UNUserNotificationCenter.h:42`, an object or null, on the main thread.
    let current: Option<Retained<AnyObject>> = unsafe { msg_send![center, delegate] };
    if current.is_some() {
        return;
    }
    // An error: the thread is ending.
    let _ = DELEGATE.try_with(|delegate| {
        let delegate = delegate.get_or_init(|| {
            // SAFETY: `NSObject`'s `new`, which takes nothing; the class has no instance variables.
            unsafe { msg_send![<Delegate as objc2::ClassType>::class(), new] }
        });
        // SAFETY: the setter of `UNUserNotificationCenter.h:42`, on the main thread. The center
        // sends the object the delegate's selectors only, and only those it answers to. The thread
        // keeps the object, which the property does not.
        let () = unsafe { msg_send![center, setDelegate: &**delegate] };
    });
}

/// The presentation options for `notification`, which arrives while the app is in front.
pub(super) fn options_for(posts: &Posts, notification: &AnyObject) -> usize {
    let Some(id) = notice_id(notification) else {
        return 0;
    };
    let content = request_in(notification).and_then(|request| content_in(&request));
    // SAFETY: the getter of `UNNotificationContent.h:81`, an `NSUInteger` enum.
    let level =
        content.map(|content| -> usize { unsafe { msg_send![&content, interruptionLevel] } });
    presentation(posts, Some(id), level == Some(LEVEL_ACTIVE))
}
