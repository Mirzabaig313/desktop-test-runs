//! What this Mac's UserNotifications can show with no notification center: the request as the
//! system reads it, the delegate, an error's meaning, and a program with no bundle identifier. No
//! test asks for the center, and none posts.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvError, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSError, NSString, ns_string};

use super::delegate::Place;
use super::{
    Completion, OWNERS, Seen, SystemCenter, UNErrorDomain, answer_of, list_handler, on_main,
    only_scheduled, options_asked, remove_from, request_of,
};
use crate::names::Names;
use crate::notices::{Center, Kind, Notice, NoticeId, Post, PostAnswer, Scope};
use crate::owners::{
    Arrival, DelegateHolder, DelegatePlace, Delivered, NoticeOwner, Presentation, Tap,
    claim_delegate, notice_id,
};

const NAMES: Names = Names::new("dev.framebind.live_update.", 4);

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

/// The request for a post of these names; `None` when they have no such slot.
fn request_with(id: NoticeId, is_first: bool, text: Option<&str>) -> Option<Retained<AnyObject>> {
    let mut notice = Notice::new("Title é");
    notice.text = text;
    let post = Post {
        id,
        is_first,
        after_ms: None,
        notice: &notice,
    };
    request_of(&NAMES, &post)
}

fn request(id: NoticeId, is_first: bool, text: Option<&str>) -> Retained<AnyObject> {
    request_with(id, is_first, text).expect("a slot of the plugin's")
}

/// The post `id`, as the system hands it back.
fn delivered(id: NoticeId, is_first: bool) -> Retained<FakeNotification> {
    FakeNotification::new(request(id, is_first, None))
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
        kind: Kind::Shown,
        due: None,
    };
    for (is_first, body) in [(true, Some("Text")), (false, None)] {
        let request = request(id, is_first, body);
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
        assert_eq!(notice_id(&NAMES, &Seen::of(&notification)), Some(id));
        assert_eq!(Seen::of(&notification).is_active(), is_first);
    }
}

#[test]
fn a_foreign_notification_is_not_ours() {
    assert_eq!(notice_id(&NAMES, &Seen::of(&foreign())), None);
    let of_another = Names::new("dev.framebind.other.", 4);
    let id = NoticeId {
        slot: 0,
        run: 1,
        number: 1,
        kind: Kind::Shown,
        due: None,
    };
    assert_eq!(
        notice_id(&of_another, &Seen::of(&delivered(id, true))),
        None
    );
    let past_the_last = NoticeId { slot: 4, ..id };
    assert!(request_with(past_the_last, true, None).is_none());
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
    let id = notice_id(&NAMES, &Seen::of(&notification));
    assert_eq!(
        id,
        Some(NoticeId {
            slot: 0,
            run: 0,
            number: 0,
            kind: Kind::Shown,
            due: None,
        })
    );
}

/// The rule of a plugin whose first show alone raises a banner, and the taps it hears of.
struct Owner(Mutex<Vec<usize>>);

impl NoticeOwner for Owner {
    fn present(&self, arrival: Arrival) -> Presentation {
        if arrival.raises_banner {
            Presentation::ListAndBanner
        } else {
            Presentation::List
        }
    }

    fn tapped(&self, tap: Tap) {
        self.0.lock().expect("no panic under it").push(tap.slot);
    }
}

define_class!(
    // SAFETY: as `FakeNotification`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindTestResponse"]
    #[ivars = Retained<FakeNotification>]
    /// A `UNNotificationResponse` as far as this crate reads one: the real one has no `init`.
    struct FakeResponse;

    impl FakeResponse {
        #[unsafe(method_id(notification))]
        fn notification(&self) -> Retained<FakeNotification> {
            self.ivars().clone()
        }
    }
);

impl FakeResponse {
    fn new(notification: Retained<FakeNotification>) -> Retained<FakeResponse> {
        let this = FakeResponse::alloc().set_ivars(notification);
        // SAFETY: `NSObject`'s `init`, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }
}

#[test]
fn the_apps_delegate_is_left_alone() {
    let own = NSObject::new();
    let own: Retained<AnyObject> = own.into_super();
    let center = FakeDelegateSlot::new(Some(own.clone()));
    assert!(!claim_delegate(&Place(&center)));
    assert!(center.holds(&own));
    assert_eq!(Place(&center).holder(), DelegateHolder::App);
}

/// The delegate, set where there was none, and called as the system calls it.
#[test]
fn a_missing_delegate_is_set_and_answers() {
    let owner = Arc::new(Owner(Mutex::default()));
    let half = OWNERS.register(NAMES, Arc::clone(&owner) as _);
    let (posts, _registration) = half.expect("the first of this process");
    let center = FakeDelegateSlot::new(None);
    assert_eq!(Place(&center).holder(), DelegateHolder::Nobody);
    assert!(claim_delegate(&Place(&center)));
    let delegate = center.held().expect("a delegate");
    assert!(claim_delegate(&Place(&center)));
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
    let id = posts.begin(0, posts.ends(0)).expect("a post");
    assert_eq!(present(&delivered(id, true)), LIST_AND_BANNER);
    assert_eq!(present(&delivered(id, false)), LIST, "a later show");
    assert_eq!(present(&foreign()), 0);
    posts.end(&[0]);
    assert_eq!(present(&delivered(id, true)), 0, "an ended one");

    let tap = |notification: Retained<FakeNotification>| {
        let responses = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&responses);
        let block = RcBlock::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        // SAFETY: `UNUserNotificationCenter.h:100`, with stand-ins that answer what is asked.
        let () = unsafe {
            msg_send![
                &delegate,
                userNotificationCenter: &*center,
                didReceiveNotificationResponse: &*FakeResponse::new(notification),
                withCompletionHandler: &*block
            ]
        };
        assert_eq!(responses.load(Ordering::SeqCst), 1, "answered once");
        std::mem::take(&mut *owner.0.lock().expect("no panic under it"))
    };
    let of_slot_2 = NoticeId { slot: 2, ..id };
    assert_eq!(tap(delivered(of_slot_2, true)), [2]);
    assert!(tap(foreign()).is_empty());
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
    let center = SystemCenter(NAMES);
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
    let scheduled = end();
    center.list_scheduled(Box::new(move |_| scheduled()));
    let asked = end();
    center.request_authorization(false, Box::new(move |()| asked()));
    let posted = end();
    let id = NoticeId {
        slot: 0,
        run: 1,
        number: 1,
        kind: Kind::Shown,
        due: None,
    };
    let post = Post {
        id,
        is_first: true,
        after_ms: None,
        notice: &Notice::new("Title"),
    };
    center.post(&post, Box::new(move |_| posted()));
    center.remove(&[0, 1, 2, 3], Scope::Both);
    drop(answered_to);
    // Every end was dropped uncalled, before its method returned.
    assert!(answered.recv().is_err());
}

define_class!(
    // SAFETY: as `FakeNotification`.
    #[unsafe(super(NSObject))]
    #[name = "FramebindTestRemovals"]
    #[ivars = RefCell<Vec<(&'static str, Vec<String>)>>]
    /// A center as far as `remove_from` uses one: it notes what it is asked to remove.
    struct FakeRemovals;

    impl FakeRemovals {
        #[unsafe(method(removePendingNotificationRequestsWithIdentifiers:))]
        fn remove_pending(&self, names: &NSArray<NSString>) {
            self.note("pending", names);
        }

        #[unsafe(method(removeDeliveredNotificationsWithIdentifiers:))]
        fn remove_delivered(&self, names: &NSArray<NSString>) {
            self.note("delivered", names);
        }
    }
);

impl FakeRemovals {
    fn new() -> Retained<FakeRemovals> {
        let this = FakeRemovals::alloc().set_ivars(RefCell::default());
        // SAFETY: `NSObject`'s `init`, which takes nothing.
        unsafe { msg_send![super(this), init] }
    }

    fn note(&self, what: &'static str, names: &NSArray<NSString>) {
        let names = (0..names.count()).map(|at| names.objectAtIndex(at).to_string());
        self.ivars().borrow_mut().push((what, names.collect()));
    }
}

/// One that waits to be delivered goes too: it would arrive after the removal.
#[test]
fn a_removal_names_pending_and_delivered() {
    let center = FakeRemovals::new();
    remove_from(&center, &NAMES, &[0, 3, 4], Scope::Both);
    let names = ["dev.framebind.live_update.0", "dev.framebind.live_update.3"];
    let names = names.map(str::to_owned).to_vec();
    assert_eq!(
        *center.ivars().borrow(),
        [("pending", names.clone()), ("delivered", names)]
    );
}

/// No test runs on the main thread, and nothing runs its queue: work that ran did so here.
#[test]
fn work_for_the_main_thread_waits_for_it() {
    assert!(!SystemCenter(NAMES).is_main_thread());
    let (ran_to, ran) = channel();
    on_main(move || {
        let _ = ran_to.send(());
    });
    assert_eq!(ran.try_recv(), Err(TryRecvError::Empty), "it is queued");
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
fn each_removal_names_its_own_list() {
    for (scope, list) in [(Scope::Shown, "delivered"), (Scope::Scheduled, "pending")] {
        let center = FakeRemovals::new();
        remove_from(&center, &NAMES, &[1], scope);
        let name = "dev.framebind.live_update.1".to_owned();
        assert_eq!(*center.ivars().borrow(), [(list, vec![name])]);
    }
}

/// The request of a post with everything a notice can have, 90 minutes ahead.
fn full_request(is_quiet: bool) -> Retained<AnyObject> {
    let mut notice = Notice::new("Title");
    notice.is_quiet = is_quiet;
    notice.has_sound = true;
    notice.thread = Some("sync");
    notice.place = Some(u32::MAX);
    let post = Post {
        id: NoticeId {
            slot: 1,
            run: 9,
            number: 7,
            kind: Kind::Scheduled,
            due: None,
        },
        is_first: true,
        after_ms: NonZeroU32::new(5_400_500),
        notice: &notice,
    };
    request_of(&NAMES, &post).expect("a slot of the plugin's")
}

#[test]
fn a_scheduled_request_has_its_time() {
    for is_quiet in [false, true] {
        let request = full_request(is_quiet);
        // SAFETY: getters of `UNNotificationRequest.h:22-25`, `UNNotificationTrigger.h:17,33` and
        // `UNNotificationContent.h:54-81`.
        unsafe {
            let trigger: Retained<AnyObject> = msg_send![&request, trigger];
            let seconds: f64 = msg_send![&trigger, timeInterval];
            assert_eq!(seconds, 5_400.5);
            let repeats: bool = msg_send![&trigger, repeats];
            assert!(!repeats);
            let content: Retained<AnyObject> = msg_send![&request, content];
            let thread: Retained<NSString> = msg_send![&content, threadIdentifier];
            assert_eq!(thread.to_string(), "dev.framebind.live_update.thread.sync");
            let sound: Option<Retained<AnyObject>> = msg_send![&content, sound];
            assert_eq!(sound.is_some(), !is_quiet);
            let level: usize = msg_send![&content, interruptionLevel];
            assert_eq!(level, usize::from(!is_quiet));
        }
    }
}

/// The system takes no delay of 0, and the shortest one is above it.
#[test]
fn the_shortest_delay_makes_a_trigger() {
    let mut notice = Notice::new("Title");
    notice.place = Some(0);
    let post = Post {
        id: NoticeId {
            slot: 0,
            run: 1,
            number: 1,
            kind: Kind::Scheduled,
            due: None,
        },
        is_first: true,
        after_ms: NonZeroU32::new(1),
        notice: &notice,
    };
    let request = request_of(&NAMES, &post).expect("a slot of the plugin's");
    assert!(Seen::of_request(Some(&request)).is_scheduled());
}

/// All that a notification carries besides its texts, read back as the system hands it over.
#[test]
fn the_info_is_four_numbers() {
    let request = full_request(false);
    let seen = Seen::of_request(Some(&request));
    assert_eq!(seen.number("dev.framebind.live_update.run"), Some(9));
    assert_eq!(seen.number("dev.framebind.live_update.post"), Some(7));
    let place = seen.number("dev.framebind.live_update.place");
    assert_eq!(place, Some(u32::MAX.into()));
    // SAFETY: getters of `UNNotificationRequest.h:22` and `UNNotificationContent.h:66`, and
    // `NSDictionary.h`'s `count`.
    let count: usize = unsafe {
        let content: Retained<AnyObject> = msg_send![&request, content];
        let info: Retained<AnyObject> = msg_send![&content, userInfo];
        msg_send![&info, count]
    };
    assert_eq!(count, 4);
}

/// A notification with `value` as its place.
fn with_place(value: &AnyObject) -> Retained<FakeNotification> {
    // SAFETY: as in `request_of`; `NSDictionary.h`'s `dictionaryWithObject:forKey:` takes an object
    // and a key that can be copied, which a string can.
    let request: Retained<AnyObject> = unsafe {
        let info: Retained<AnyObject> = msg_send![
            class!(NSDictionary),
            dictionaryWithObject: value,
            forKey: ns_string!("dev.framebind.live_update.place")
        ];
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        let () = msg_send![&content, setUserInfo: &*info];
        msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: ns_string!("dev.framebind.live_update.0"),
            content: &*content,
            trigger: None::<&AnyObject>
        ]
    };
    FakeNotification::new(request)
}

#[test]
fn only_a_whole_number_is_read() {
    let place =
        |value: &AnyObject| Seen::of(&with_place(value)).number("dev.framebind.live_update.place");
    assert_eq!(place(ns_string!("0")), Some(0));
    assert_eq!(
        place(ns_string!("9223372036854775807")),
        Some(i64::MAX as u64)
    );
    for text in [
        "",
        " 1",
        "1 ",
        "01",
        "+1",
        "-1",
        "1x",
        "1.0",
        "x",
        "9223372036854775808",
        "\u{0661}",
    ] {
        assert_eq!(place(&NSString::from_str(text)), None, "{text:?}");
    }
    // SAFETY: `NSValue.h`'s `numberWithInt:`, which returns an object.
    let number: Retained<AnyObject> = unsafe { msg_send![class!(NSNumber), numberWithInt: 1_i32] };
    assert_eq!(place(&number), None, "not what a post writes");
}

/// The block of each list, called as the system calls it.
#[test]
fn a_list_has_the_plugins_own() {
    let id = NoticeId {
        slot: 2,
        run: 9,
        number: 7,
        kind: Kind::Shown,
        due: None,
    };
    let shown = delivered(id, true).into_super().into_super();
    let foreign = foreign().into_super().into_super();
    let listed = NSArray::from_retained_slice(&[foreign, shown]);
    let (ids_to, ids) = channel();
    let handler = list_handler(
        NAMES,
        Box::new(move |ids| ids_to.send(ids).unwrap()),
        Seen::of,
    );
    handler.call((Retained::as_ptr(&listed).cast_mut(),));
    assert_eq!(ids.recv(), Ok(vec![id]));

    let pending = NSArray::from_retained_slice(&[full_request(false)]);
    let (ids_to, ids) = channel();
    let see = |request: &AnyObject| Seen::of_request(Some(request));
    let handler = list_handler(NAMES, Box::new(move |ids| ids_to.send(ids).unwrap()), see);
    handler.call((Retained::as_ptr(&pending).cast_mut(),));
    let scheduled = NoticeId {
        slot: 1,
        kind: Kind::Scheduled,
        ..id
    };
    let mut waiting = ids.recv().expect("it is asked");
    let due = waiting[0].due.take();
    assert!(due.is_some_and(|due| due > Instant::now()), "{due:?}");
    assert_eq!(waiting, [scheduled]);

    let (ids_to, ids) = channel::<Vec<NoticeId>>();
    let handler = list_handler(
        NAMES,
        Box::new(move |ids| ids_to.send(ids).unwrap()),
        Seen::of,
    );
    handler.call((ptr::null_mut(),));
    drop(handler);
    assert!(ids.recv().is_err(), "nothing that is no list is one");
}

/// Mac Catalyst and the Mac have no page, and the answer needs no main thread.
#[cfg(any(target_os = "macos", target_abi = "macabi"))]
#[test]
fn a_mac_has_no_settings_page() {
    let (opened_to, opened) = channel();
    SystemCenter(NAMES).open_settings(Box::new(move |is_open| {
        let _ = opened_to.send(is_open);
    }));
    assert_eq!(opened.try_recv(), Ok(false));
}

#[test]
fn the_sound_is_asked_for_with_the_alert() {
    assert_eq!(options_asked(false), 1 << 2);
    assert_eq!(options_asked(true), 1 << 2 | 1 << 1);
}

/// A post with no trigger can be pending too, for a moment.
#[test]
fn only_those_with_a_time_are_scheduled() {
    let shown = NoticeId {
        slot: 1,
        run: 1,
        number: 1,
        kind: Kind::Shown,
        due: None,
    };
    let scheduled = NoticeId {
        kind: Kind::Scheduled,
        ..shown
    };
    assert_eq!(only_scheduled(vec![shown, scheduled]), [scheduled]);
}

#[test]
fn work_for_later_runs_once() {
    let (ran_to, ran) = channel();
    let asked = Instant::now();
    SystemCenter(NAMES).after(
        20,
        Box::new(move || ran_to.send(()).expect("the test waits")),
    );
    ran.recv_timeout(Duration::from_secs(10)).expect("it runs");
    assert!(asked.elapsed() >= Duration::from_millis(20));
    assert_eq!(ran.recv(), Err(RecvError), "and lets go of what it had");
}

/// A Mac suspends no app that left the front.
#[cfg(any(target_os = "macos", target_abi = "macabi"))]
#[test]
fn a_mac_gives_no_background_task() {
    let task = SystemCenter(NAMES).begin_background_task(Box::new(|| {}));
    assert!(task.is_none());
}
