//! The notification center's delegate, for an app that has none.
//!
//! The center has one delegate, which it holds weakly (`UNUserNotificationCenter.h:42`), so the
//! main thread keeps this one for the life of the process. It has no state of its own: it asks the
//! owners of the process.

use std::cell::OnceCell;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send};

use super::{OWNERS, Seen};
use crate::guard::guarded;
use crate::owners::{DelegateHolder, DelegatePlace, Presentation};

/// `UNNotificationPresentationOptionList` (`UNUserNotificationCenter.h:85`).
const PRESENT_IN_LIST: usize = 1 << 3;
/// `UNNotificationPresentationOptionBanner` (`UNUserNotificationCenter.h:86`).
const PRESENT_BANNER: usize = 1 << 4;

thread_local! {
    /// The main thread's, the one thread that sets a delegate.
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and `Delegate` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindNoticeDelegate"]
    /// Asks the owner of each notification, and shows no other while the app is in front.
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
            let shown = guarded(|| OWNERS.presentation_of(&Seen::of(notification)));
            completion.call((options_of(shown.unwrap_or(Presentation::Nothing)),));
        }

        /// `UNUserNotificationCenter.h:100`. No notification of this crate's has an action of its
        /// own, so what the user did with one is a tap.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &AnyObject,
            response: &AnyObject,
            completion: &DynBlock<dyn Fn()>,
        ) {
            guarded(|| {
                // SAFETY: the getter of `UNNotificationResponse.h:21`, an object.
                let tapped: Option<Retained<AnyObject>> =
                    unsafe { msg_send![response, notification] };
                if let Some(tapped) = tapped {
                    OWNERS.tapped(&Seen::of(&tapped));
                }
            });
            completion.call(());
        }
    }
);

fn options_of(shown: Presentation) -> usize {
    match shown {
        Presentation::Nothing => 0,
        Presentation::List => PRESENT_IN_LIST,
        Presentation::ListAndBanner => PRESENT_IN_LIST | PRESENT_BANNER,
    }
}

/// The delegate of a center. Main thread.
pub(super) struct Place<'a>(pub(super) &'a AnyObject);

impl DelegatePlace for Place<'_> {
    fn holder(&self) -> DelegateHolder {
        // SAFETY: the getter of `UNUserNotificationCenter.h:42`, an object or null, on the main
        // thread.
        let current: Option<Retained<AnyObject>> = unsafe { msg_send![self.0, delegate] };
        let Some(current) = current else {
            return DelegateHolder::Nobody;
        };
        let is_current = |delegate: &OnceCell<Retained<Delegate>>| {
            let ours = delegate.get().map(|ours| Retained::as_ptr(ours).cast());
            ours == Some(Retained::as_ptr(&current))
        };
        // An error: the thread is ending.
        if DELEGATE.try_with(is_current).unwrap_or(false) {
            DelegateHolder::Ours
        } else {
            DelegateHolder::App
        }
    }

    fn set_ours(&self) {
        // An error: the thread is ending.
        let _ = DELEGATE.try_with(|delegate| {
            let delegate = delegate.get_or_init(|| {
                // SAFETY: `NSObject`'s `new`, which takes nothing; the class has no instance
                // variables.
                unsafe { msg_send![<Delegate as objc2::ClassType>::class(), new] }
            });
            // SAFETY: the setter of `UNUserNotificationCenter.h:42`, on the main thread. The center
            // sends the object the delegate's selectors only, and only those it answers to. The
            // thread keeps the object, which the property does not.
            let () = unsafe { msg_send![self.0, setDelegate: &**delegate] };
        });
    }
}
