//! What this Mac's UserNotifications can show with no notification center: the request as the
//! system reads it, the delegate, an error's meaning, and a program with no bundle identifier. No
//! test asks for the center, and none posts.

use std::cell::{Cell, RefCell};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, class, define_class, msg_send};
use objc2_foundation::{NSError, NSString, ns_string};

use super::delegate::{install, options_for};
use super::{Completion, POSTS, SystemCenter, UNErrorDomain, answer_of, notice_id, request_of};
use crate::notifier::{Center, Notice, NoticeId, PostAnswer, Posts};

const LIST: usize = 1 << 3;
const LIST_AND_BANNER: usize = LIST | 1 << 4;

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and the class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindTestNotification"]
    #[ivars = Retained<AnyObject>]
    /// A `UNNotification` as far as this crate reads one: `UNNotification` itself has no `init`.
    struct FakeNotification;

    impl FakeNotification {
        #[unsafe(method_id(request))]
        fn request(&self) -> Retained<AnyObject> {
            self.ivars().clone()
        }
    }
);

impl FakeNotification {
    fn new(request: Retained<AnyObject>) -> Retained<FakeNotification> {
        let this = FakeNotification::alloc().set_ivars(request);
        // SAFETY: `NSObject`'s `init`, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    // SAFETY: as `FakeNotification`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindTestCenter"]
    #[ivars = RefCell<Option<Retained<AnyObject>>>]
    /// A center as far as `install` uses one.
    struct FakeDelegateSlot;

    impl FakeDelegateSlot {
        #[unsafe(method_id(delegate))]
        fn delegate(&self) -> Option<Retained<AnyObject>> {
            self.ivars().borrow().clone()
        }

        #[unsafe(method(setDelegate:))]
        fn set_delegate(&self, delegate: Option<&AnyObject>) {
            // SAFETY: an object that lives through this call; the slot keeps a reference.
            let delegate = delegate.and_then(|d| unsafe { Retained::retain(ptr::from_ref(d).cast_mut()) });
            *self.ivars().borrow_mut() = delegate;
        }
    }
);

impl FakeDelegateSlot {
    fn new(delegate: Option<Retained<AnyObject>>) -> Retained<FakeDelegateSlot> {
        let this = FakeDelegateSlot::alloc().set_ivars(RefCell::new(delegate));
        // SAFETY: `NSObject`'s `init`, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }

    fn held(&self) -> Option<Retained<AnyObject>> {
        self.ivars().borrow().clone()
    }

    fn holds(&self, delegate: &AnyObject) -> bool {
        self.held()
            .is_some_and(|held| ptr::eq(&raw const *held, delegate))
    }
}

fn notice(id: NoticeId, is_first: bool, body: Option<&str>) -> Notice<'_> {
    Notice {
        id,
        is_first,
        title: "Title é",
        body,
    }
}

/// A notification of this crate's with this post number, as the system hands it back.
fn delivered(slot: usize, number: u64, is_first: bool) -> Retained<FakeNotification> {
    FakeNotification::new(request_of(&notice(
        NoticeId {
            slot,
            run: POSTS.run(),
            number,
        },
        is_first,
        None,
    )))
}

/// A notification of the app's own.
fn foreign() -> Retained<FakeNotification> {
    // SAFETY: as in `request_of`.
    let request: Retained<AnyObject> = unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: ns_string!("dev.framebind.live_update.4"),
            content: &*content,
            trigger: None::<&AnyObject>
        ]
    };
    FakeNotification::new(request)
}

#[test]
fn the_request_holds_the_notice() {
    let id = NoticeId {
        slot: 2,
        run: 9,
        number: 7,
    };
    for (is_first, body) in [(true, Some("Text")), (false, None)] {
        let request = request_of(&notice(id, is_first, body));
        // SAFETY: getters of `UNNotificationRequest.h:19-25` and `UNNotificationContent.h:42-81`.
        unsafe {
            let name: Retained<NSString> = msg_send![&request, identifier];
            assert_eq!(name.to_string(), "dev.framebind.live_update.2");
            let trigger: Option<Retained<AnyObject>> = msg_send![&request, trigger];
            assert!(trigger.is_none(), "it is delivered at once");
            let content: Retained<AnyObject> = msg_send![&request, content];
            let title: Retained<NSString> = msg_send![&content, title];
            let text: Option<Retained<NSString>> = msg_send![&content, body];
            let subtitle: Option<Retained<NSString>> = msg_send![&content, subtitle];
            assert_eq!(title.to_string(), "Title é");
            assert_eq!(text.map(|text| text.to_string()).as_deref(), body);
            assert!(subtitle.is_none());
            let sound: Option<Retained<AnyObject>> = msg_send![&content, sound];
            assert!(sound.is_none());
            let level: usize = msg_send![&content, interruptionLevel];
            assert_eq!(level, usize::from(is_first), "active, then passive");
        }
        let notification = FakeNotification::new(request);
        assert_eq!(notice_id(&notification), Some(id));
    }
}

#[test]
fn a_foreign_notification_is_not_ours() {
    assert_eq!(notice_id(&foreign()), None);
}

#[test]
fn a_notice_with_no_number_is_over() {
    // SAFETY: as in `request_of`; the content has no `userInfo`.
    let request: Retained<AnyObject> = unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: ns_string!("dev.framebind.live_update.0"),
            content: &*content,
            trigger: None::<&AnyObject>
        ]
    };
    let notification = FakeNotification::new(request);
    let id = notice_id(&notification);
    assert_eq!(
        id,
        Some(NoticeId {
            slot: 0,
            run: 0,
            number: 0
        })
    );
    assert_eq!(options_for(&Posts::new(POSTS.run()), &notification), 0);
}

#[test]
fn a_first_show_alone_raises_a_banner() {
    let posts = Posts::new(POSTS.run());
    assert_eq!(options_for(&posts, &delivered(1, 1, true)), LIST_AND_BANNER);
    assert_eq!(options_for(&posts, &delivered(1, 1, false)), LIST);
    assert_eq!(options_for(&posts, &foreign()), 0);
}

#[test]
fn the_apps_delegate_is_left_alone() {
    let own = NSObject::new();
    let own: Retained<AnyObject> = own.into_super();
    let center = FakeDelegateSlot::new(Some(own.clone()));
    install(&center);
    assert!(center.holds(&own));
}

/// The delegate, set where there was none, and called as the system calls it.
#[test]
fn a_missing_delegate_is_set_and_answers() {
    let center = FakeDelegateSlot::new(None);
    install(&center);
    let delegate = center.held().expect("a delegate");
    install(&center);
    assert!(center.holds(&delegate), "the same one");

    let present = |notification: &FakeNotification| {
        let (calls, options) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(9)));
        let block = {
            let (calls, options) = (Arc::clone(&calls), Arc::clone(&options));
            RcBlock::new(move |given: usize| {
                calls.fetch_add(1, Ordering::SeqCst);
                options.store(given, Ordering::SeqCst);
            })
        };
        // SAFETY: `UNUserNotificationCenter.h:97`, with stand-ins that answer what is asked.
        let () = unsafe {
            msg_send![
                &delegate,
                userNotificationCenter: &*center,
                willPresentNotification: notification,
                withCompletionHandler: &*block
            ]
        };
        assert_eq!(calls.load(Ordering::SeqCst), 1, "answered once");
        options.load(Ordering::SeqCst)
    };
    // Past any number this process gives: no other test posts under the process's own numbers.
    assert_eq!(present(&delivered(0, 1 << 40, true)), LIST_AND_BANNER);
    assert_eq!(present(&delivered(0, 0, true)), 0, "an ended one");
    assert_eq!(present(&foreign()), 0);
    assert!(Arc::ptr_eq(&POSTS, &super::posts()), "the delegate's posts");

    let responses = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&responses);
    let block = RcBlock::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    // SAFETY: `UNUserNotificationCenter.h:100`; the delegate reads nothing of the response.
    let () = unsafe {
        msg_send![
            &delegate,
            userNotificationCenter: &*center,
            didReceiveNotificationResponse: &*foreign(),
            withCompletionHandler: &*block
        ]
    };
    assert_eq!(responses.load(Ordering::SeqCst), 1);
}

#[test]
fn an_error_says_why_a_post_failed() {
    // SAFETY: a constant string of UserNotifications'.
    let domain = unsafe { UNErrorDomain };
    let error = |domain: &NSString, code: isize| {
        // SAFETY: `NSError.h`'s `errorWithDomain:code:userInfo:`, whose info may be null.
        let error: Retained<NSError> = unsafe {
            msg_send![
                class!(NSError),
                errorWithDomain: domain,
                code: code,
                userInfo: None::<&AnyObject>
            ]
        };
        answer_of(Some(&error))
    };
    assert_eq!(answer_of(None), PostAnswer::Posted);
    assert_eq!(error(domain, 1), PostAnswer::NotAllowed);
    assert_eq!(error(domain, 1401), PostAnswer::Failed);
    assert_eq!(error(ns_string!("other"), 1), PostAnswer::Failed);
}

#[test]
fn a_program_with_no_bundle_asks_nothing() {
    let center = SystemCenter;
    assert!(!center.is_available());
    let (answered_to, answered) = channel::<()>();
    let end = || {
        let answered_to = answered_to.clone();
        move || {
            let _ = answered_to.send(());
        }
    };
    let status = end();
    center.read_status(Box::new(move |_| status()));
    let list = end();
    center.list(Box::new(move |_| list()));
    let asked = end();
    center.request_authorization(Box::new(move |()| asked()));
    let posted = end();
    let id = NoticeId {
        slot: 0,
        run: 1,
        number: 1,
    };
    center.post(&notice(id, true, None), Box::new(move |_| posted()));
    center.remove(&[0, 1, 2, 3]);
    drop(answered_to);
    // Every end was dropped uncalled, before its method returned.
    assert!(answered.recv().is_err());
}

#[test]
fn a_completion_ends_its_call_once() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let completion = Completion::new(Box::new(move |_: u8| {
        counted.fetch_add(1, Ordering::SeqCst);
        panic!("a call's fault");
    }));
    completion.end_with(|| Some(1));
    completion.end_with(|| Some(2));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// What a block that goes uncalled drops can panic too, in the system's frames.
#[test]
fn a_dropped_completion_keeps_its_panic() {
    struct Loud(Cell<bool>);
    impl Drop for Loud {
        fn drop(&mut self) {
            assert!(self.0.get(), "a drop's fault");
        }
    }
    let loud = Loud(Cell::new(false));
    drop(Completion::new(Box::new(move |_: u8| drop(loud))));
}

#[test]
fn a_run_has_a_number_of_its_own() {
    let run = super::run_number();
    assert_ne!(run, 0);
    // Foundation reads it back as a signed number.
    assert!(i64::try_from(run).is_ok());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = u64::try_from(now.expect("after 1970").as_millis()).expect("a time");
    assert!((run >> 20).abs_diff(now) < 10_000, "its start");
    assert_eq!(run & 0xf_ffff, u64::from(std::process::id()) & 0xf_ffff);
}
