//! When a notification is gone for certain, and what shows while the app is in front.

use std::num::NonZeroU32;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{
    Authorization, Kind, Notice, NoticeError, NoticeId, Notices, PostAnswer, Posts, Removal,
    SECOND_REMOVAL_MS, ShowAnswer, presentation,
};
use crate::names::Names;
use crate::owners::Presentation::{List, ListAndBanner, Nothing};
use crate::owners::{Arrival, NoticeOwner, Presentation, Tap};
use crate::testing::{self, Asked, CenterState, DelegateHolder, FakeCenter, FakeNotice, LONG};

/// The run of the app that the tests post in.
const RUN: u64 = 5;

const NAMES: Names = Names::new("dev.framebind.example.", 4);

/// An owner that nobody asks here.
struct Silent;

impl NoticeOwner for Silent {
    fn present(&self, _arrival: Arrival) -> Presentation {
        Nothing
    }

    fn tapped(&self, _tap: Tap) {}
}

/// The notifications of these posts on `center`.
fn notices(center: &Arc<FakeCenter>, posts: &Arc<Posts>, wait: Duration) -> Notices {
    let notices = testing::notices(center, NAMES, Arc::new(Silent), wait);
    Notices {
        posts: Arc::clone(posts),
        ..notices.expect("the center's one plugin")
    }
}

fn fakes() -> (Arc<FakeCenter>, Arc<Posts>) {
    (Arc::new(FakeCenter::new()), Arc::new(Posts::new(RUN, 4)))
}

fn list(center: &FakeCenter, id: NoticeId) {
    let notice = FakeNotice::of(&NAMES, id, true);
    center.read(|state| state.list.push(notice));
}

/// A post in `slot` that nothing ended.
fn post(posts: &Posts, slot: usize) -> NoticeId {
    posts.begin(slot, posts.ends(slot)).expect("a post")
}

fn end(notices: &Notices, slots: &[usize]) -> Result<Removal, NoticeError> {
    notices.begin_removal(slots).finish()
}

#[test]
fn a_listed_post_that_goes_is_done() {
    let (center, posts) = fakes();
    let id = post(&posts, 1);
    list(&center, id);
    assert_eq!(
        end(&notices(&center, &posts, LONG), &[1]),
        Ok(Removal::Done)
    );
    assert!(center.read(|state| state.list.is_empty()));
    assert_eq!(
        presentation(&posts, Some(id), ListAndBanner),
        Nothing,
        "nor in front"
    );
}

#[test]
fn a_post_not_listed_is_asked_for() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    post(&posts, 1);
    assert_eq!(end(&notices, &[0]), Ok(Removal::Done), "another slot");
    assert_eq!(end(&notices, &[0, 1]), Ok(Removal::Asked));
    posts.age_removals();
    assert_eq!(end(&notices, &[1]), Ok(Removal::Done), "the second end");
    // The system takes the post only now, and delivers it later still.
    posts.landed(1);
    assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
}

#[test]
fn an_older_post_proves_nothing_of_a_newer() {
    let (center, posts) = fakes();
    let old = post(&posts, 1);
    post(&posts, 1);
    list(&center, old);
    let end = end(&notices(&center, &posts, LONG), &[1]);
    assert_eq!(end, Ok(Removal::Asked));
}

#[test]
fn what_an_earlier_run_left_goes() {
    let (center, posts) = fakes();
    list(
        &center,
        NoticeId {
            slot: 3,
            run: RUN + 1,
            number: 70,
            kind: Kind::Shown,
            due: None,
        },
    );
    let end = end(&notices(&center, &posts, LONG), &[0, 1, 2, 3]);
    assert_eq!(end, Ok(Removal::Done));
    assert!(center.read(|state| state.list.is_empty()));
}

#[test]
fn a_slow_removal_is_waited_for() {
    let (center, posts) = fakes();
    list(&center, post(&posts, 1));
    list(&center, post(&posts, 2));
    center.read(|state| state.removals_ignored = 2);
    assert_eq!(
        end(&notices(&center, &posts, LONG), &[1]),
        Ok(Removal::Done)
    );
    assert_eq!(center.read(|state| state.removed.len()), 3, "asked again");
    assert_eq!(center.read(|state| state.list.len()), 1, "the other stays");
}

#[test]
fn a_notification_that_stays_is_an_error() {
    let (center, posts) = fakes();
    list(&center, post(&posts, 1));
    center.read(|state| state.removals_ignored = usize::MAX);
    assert!(end(&notices(&center, &posts, Duration::ZERO), &[1]).is_err());
}

#[test]
fn a_silent_list_still_gets_the_removal() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::List));
    assert!(end(&notices(&center, &posts, Duration::ZERO), &[1]).is_err());
    assert_eq!(center.read(|state| state.removed.clone()), [[1]]);
}

#[test]
fn only_a_running_live_update_shows_in_front() {
    let posts = Posts::new(RUN, 4);
    let id = post(&posts, 1);
    assert_eq!(presentation(&posts, Some(id), ListAndBanner), ListAndBanner);
    assert_eq!(presentation(&posts, Some(id), List), List);
    assert_eq!(
        presentation(&posts, None, ListAndBanner),
        Nothing,
        "not this crate's"
    );
    let no_number = NoticeId { number: 0, ..id };
    assert_eq!(
        presentation(&posts, Some(no_number), ListAndBanner),
        Nothing
    );
    posts.end(&[1]);
    assert_eq!(
        presentation(&posts, Some(id), ListAndBanner),
        Nothing,
        "it ended"
    );
    let next = post(&posts, 1);
    assert_eq!(
        presentation(&posts, Some(id), ListAndBanner),
        Nothing,
        "still over"
    );
    assert_eq!(
        presentation(&posts, Some(next), ListAndBanner),
        ListAndBanner
    );
}

/// A post of a killed run, or of a second instance, has numbers of its own.
#[test]
fn another_runs_post_proves_nothing() {
    let (center, posts) = fakes();
    let id = post(&posts, 1);
    let other = NoticeId {
        run: RUN + 1,
        number: 70,
        ..id
    };
    list(&center, other);
    assert_eq!(
        end(&notices(&center, &posts, LONG), &[1]),
        Ok(Removal::Asked)
    );
    assert_eq!(
        presentation(&posts, Some(other), ListAndBanner),
        Nothing,
        "nor in front"
    );
}

#[test]
fn an_end_refuses_the_post_behind_it() {
    let posts = Posts::new(RUN, 4);
    let (own, other) = (posts.ends(1), posts.ends(2));
    posts.end(&[1]);
    assert_eq!(posts.begin(1, own), None);
    assert!(posts.begin(2, other).is_some(), "another slot");
    assert!(posts.begin(1, posts.ends(1)).is_some(), "a later show");
}

#[test]
fn a_removal_is_asked_for_before_any_wait() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    let ending = notices.begin_removal(&[1]);
    assert_eq!(center.read(|state| state.removed.clone()), [[1]]);
    assert_eq!(ending.finish(), Ok(Removal::Done));
}

fn show(notices: &Notices, is_first: bool) -> Result<ShowAnswer, NoticeError> {
    notices.show(1, is_first, &Notice::new("T"), || {})
}

/// Two posts under one name at once could land in either order.
#[test]
fn two_shows_of_a_slot_never_overlap() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Status));
    let notices = notices(&center, &posts, LONG);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| show(&notices, false));
        center.wait_until(|state| state.asked == [Asked::Status]);
        assert_eq!(show(&notices, false), Err(NoticeError::NotPosted));
        assert_eq!(center.read(|state| state.asked.len()), 1, "it asks nothing");
        center.release();
        assert_eq!(first.join().expect("no panic"), Ok(ShowAnswer::Shown));
    });
    assert_eq!(show(&notices, false), Ok(ShowAnswer::Shown), "a later one");
}

#[test]
fn a_failed_show_leaves_its_slot() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Status));
    let silent = notices(&center, &posts, Duration::ZERO);
    assert_eq!(show(&silent, false), Err(NoticeError::NoAnswer));
    center.release();
    let answering = notices(&center, &posts, LONG);
    assert_eq!(show(&answering, false), Ok(ShowAnswer::Shown));
}

#[test]
fn a_removal_stops_the_show_that_waits() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Status));
    let notices = notices(&center, &posts, LONG);
    std::thread::scope(|scope| {
        let shown = scope.spawn(|| show(&notices, false));
        center.wait_until(|state| state.asked == [Asked::Status]);
        assert_eq!(end(&notices, &[1]), Ok(Removal::Done));
        center.release();
        assert_eq!(shown.join().expect("no panic"), Err(NoticeError::Removed));
    });
    assert!(center.read(|state| state.posted.is_empty()));
}

#[test]
fn a_closing_half_shows_nothing() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    assert!(!notices.is_closing());
    notices.close();
    assert!(notices.is_closing());
    assert_eq!(show(&notices, true), Err(NoticeError::Closing));
    assert!(center.read(|state| state.posted.is_empty()));
}

#[test]
fn a_late_post_is_told_of() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Post));
    let notices = notices(&center, &posts, Duration::ZERO);
    let landed = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&landed);
    // The fake answers the status inside the call, so a wait of nothing still has it.
    let shown = notices.show(1, false, &Notice::new("T"), move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(shown, Err(NoticeError::NotPosted));
    assert_eq!(landed.load(Ordering::SeqCst), 0);
    center.release();
    assert_eq!(landed.load(Ordering::SeqCst), 1);
}

/// Two removals can find nothing while the system has not answered a post at all.
#[test]
fn a_late_post_makes_removals_begin_again() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Post));
    let giving_up = notices(&center, &posts, Duration::ZERO);
    assert_eq!(show(&giving_up, false), Err(NoticeError::NotPosted));
    center.read(|state| state.list.clear());
    let notices = notices(&center, &posts, LONG);
    assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
    posts.age_removals();
    assert_eq!(end(&notices, &[1]), Ok(Removal::Done));
    center.release();
    assert_eq!(end(&notices, &[1]), Ok(Removal::Asked), "it landed");
}

#[test]
fn a_second_removal_that_comes_early_is_a_first() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    post(&posts, 1);
    for _ in 0..3 {
        assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
    }
    posts.age_removals();
    assert_eq!(end(&notices, &[1]), Ok(Removal::Done));
    assert_eq!(end(&notices, &[1]), Ok(Removal::Done), "none is on its way");
}

/// The slot of an ended notification that can still arrive.
fn ended_unseen(center: &Arc<FakeCenter>, posts: &Arc<Posts>) -> Notices {
    let notices = notices(center, posts, LONG);
    post(posts, 1);
    assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
    notices
}

/// The half removes nothing after a refusal, so this is none.
#[test]
fn a_refused_show_keeps_the_second_removal() {
    for refuse in [
        |state: &mut CenterState| state.status = 1,
        |state: &mut CenterState| state.post_answer = PostAnswer::NotAllowed,
    ] {
        let (center, posts) = fakes();
        let notices = ended_unseen(&center, &posts);
        center.read(refuse);
        assert_eq!(show(&notices, false), Err(NoticeError::NotPosted));
        assert_eq!(end(&notices, &[1]), Ok(Removal::Asked), "it comes early");
        posts.age_removals();
        assert_eq!(end(&notices, &[1]), Ok(Removal::Done), "the second one");
        // With nothing owed the refusal is one, and leaves nothing to remove.
        assert_eq!(show(&notices, false), Ok(ShowAnswer::NotificationsOff));
        assert_eq!(end(&notices, &[1]), Ok(Removal::Done));
    }
}

/// What is learned of a slot while the system has not answered outweighs what was known before.
#[test]
fn a_refusal_takes_back_no_news() {
    let learns: [fn(&Notices); 2] = [
        |notices| notices.posts.landed(1),
        |notices| assert_eq!(end(notices, &[1]), Ok(Removal::Asked)),
    ];
    for learn in learns {
        let (center, posts) = fakes();
        let notices = notices(&center, &posts, LONG);
        center.read(|state| {
            state.holds = Some(Asked::Post);
            state.post_answer = PostAnswer::NotAllowed;
        });
        std::thread::scope(|scope| {
            let shown = scope.spawn(|| show(&notices, false));
            center.wait_until(|state| state.asked.contains(&Asked::Post));
            learn(&notices);
            center.release();
            assert_eq!(
                shown.join().expect("no panic"),
                Ok(ShowAnswer::NotificationsOff)
            );
        });
        assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
    }
}

#[test]
fn a_late_refusal_is_not_told_of() {
    let (center, posts) = fakes();
    center.read(|state| {
        state.holds = Some(Asked::Post);
        state.post_answer = PostAnswer::Failed;
    });
    let notices = notices(&center, &posts, Duration::ZERO);
    let shown = notices.show(1, false, &Notice::new("T"), || panic!("it did not land"));
    assert_eq!(shown, Err(NoticeError::NotPosted));
    center.release();
}

#[test]
fn each_status_has_its_meaning() {
    for (status, expected) in [
        (-1, Authorization::Denied),
        (0, Authorization::NotAsked),
        (1, Authorization::Denied),
        (2, Authorization::Allowed),
        (3, Authorization::Allowed),
        (4, Authorization::Allowed),
        (5, Authorization::Denied),
    ] {
        let (center, posts) = fakes();
        center.read(|state| state.status = status);
        let notices = notices(&center, &posts, LONG);
        assert_eq!(notices.authorization(), Ok(expected), "status {status}");
        let (answer_to, answer) = channel();
        notices.request_authorization(Box::new(move |said| {
            let _ = answer_to.send(said);
        }));
        assert_eq!(answer.recv(), Ok(Ok(expected)), "status {status}");
    }
}

#[test]
fn a_program_with_no_center_has_none() {
    let (center, posts) = fakes();
    center.read(|state| state.is_available = false);
    let notices = notices(&center, &posts, LONG);
    assert_eq!(notices.authorization(), Err(NoticeError::NoCenter));
    assert_eq!(show(&notices, true), Err(NoticeError::NoCenter));
    assert_eq!(end(&notices, &[0, 1, 2, 3]), Ok(Removal::Done));
    assert!(center.read(|state| state.asked.is_empty()));
}

#[test]
fn a_claim_says_whose_the_taps_are() {
    for (holder, expected) in [(DelegateHolder::Nobody, true), (DelegateHolder::App, false)] {
        let (center, posts) = fakes();
        center.read(|state| state.delegate = holder);
        let is_ours = Arc::new(Mutex::new(None));
        let told = Arc::clone(&is_ours);
        let claim = move |ours| *told.lock().expect("no panic under it") = Some(ours);
        notices(&center, &posts, LONG).claim_delegate(Box::new(claim));
        let said = *is_ours.lock().expect("no panic under it");
        assert_eq!(said, Some(expected), "{holder:?}");
    }
}

#[test]
#[should_panic(expected = "the plugin has no such slot")]
fn a_show_past_the_last_slot_panics() {
    let (center, posts) = fakes();
    let _ = notices(&center, &posts, LONG).show(4, true, &Notice::new("T"), || {});
}

#[test]
#[should_panic(expected = "the plugin has no such slot")]
fn a_removal_past_the_last_slot_panics() {
    let (center, posts) = fakes();
    let _ = notices(&center, &posts, LONG).begin_removal(&[0, 4]);
}

#[test]
fn debug_shows_lengths_only() {
    let (center, posts) = fakes();
    let mut notice = Notice::new("Secret title");
    notice.text = Some("Secret text");
    let notices = notices(&center, &posts, LONG);
    let shown = notices.show(1, true, &notice, || {});
    assert_eq!(shown, Ok(ShowAnswer::Shown));
    let ending = notices.begin_removal(&[1]);
    for printed in [
        format!("{notice:?}"),
        format!("{notices:?}"),
        format!("{ending:?}"),
        format!("{center:?}"),
    ] {
        assert!(!printed.contains("Secret"), "{printed}");
    }
    assert!(format!("{notice:?}").contains("title_bytes: 12"));
}

#[test]
fn a_call_that_waits_refuses_the_main_thread() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    let calls: [fn(&Notices); 3] = [
        |notices| {
            let _ = notices.authorization();
        },
        |notices| {
            let _ = show(notices, true);
        },
        |notices| {
            let _ = end(notices, &[1]);
        },
    ];
    for call in calls {
        call(&notices);
        center.read(|state| state.is_main_thread = true);
        let refused = catch_unwind(AssertUnwindSafe(|| call(&notices)));
        assert!(refused.is_err());
        center.read(|state| state.is_main_thread = false);
    }
    // These wait for nothing.
    center.read(|state| state.is_main_thread = true);
    notices.claim_delegate(Box::new(|_| {}));
    notices.request_authorization(Box::new(|_| {}));
    notices.close();
}

/// What the main thread has not got to is not there.
#[test]
fn a_held_delegate_is_not_set() {
    let (center, posts) = fakes();
    center.read(|state| state.holds = Some(Asked::Delegate));
    notices(&center, &posts, LONG).claim_delegate(Box::new(|_| {}));
    let holder = || center.read(|state| state.delegate);
    assert_eq!(holder(), DelegateHolder::Nobody);
    center.release();
    assert_eq!(holder(), DelegateHolder::Ours);
}

/// Two plugins on one center: neither lists, replaces or removes what is the other's or the app's.
#[test]
fn two_plugins_share_one_center() {
    const OTHER: Names = Names::new("dev.framebind.other.", 4);
    let center = Arc::new(FakeCenter::new());
    let own = FakeNotice::named("the app's own");
    center.read(|state| state.list.push(own.clone()));
    let [first, second] = [NAMES, OTHER].map(|names| {
        let notices = testing::notices(&center, names, Arc::new(Silent), LONG);
        notices.expect("there is room")
    });
    for notices in [&first, &second] {
        assert_eq!(show(notices, true), Ok(ShowAnswer::Shown));
    }
    assert_eq!(center.read(|state| state.list.len()), 3);
    assert_eq!(end(&first, &[0, 1, 2, 3]), Ok(Removal::Done));
    let left = center.read(|state| state.list.clone());
    assert_eq!(left.len(), 2);
    assert_eq!(left[0], own);
    assert_eq!(end(&second, &[1]), Ok(Removal::Done));
    assert_eq!(center.read(|state| state.list.clone()), [own]);
}

/// An owner that counts the taps it hears of.
#[derive(Default)]
struct Counting(AtomicUsize);

impl NoticeOwner for Counting {
    fn present(&self, _arrival: Arrival) -> Presentation {
        List
    }

    fn tapped(&self, _tap: Tap) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_close_gives_the_taps_back() {
    let center = Arc::new(FakeCenter::new());
    let owners = [Arc::new(Counting::default()), Arc::new(Counting::default())];
    let [first, second] = owners.each_ref().map(|owner| {
        let notices = testing::notices(&center, NAMES, Arc::clone(owner) as _, LONG);
        notices.expect("there is room")
    });
    first.claim_delegate(Box::new(|_| {}));
    let taps = || {
        center.tap(&FakeNotice::named("dev.framebind.example.0"));
        owners
            .each_ref()
            .map(|owner| owner.0.load(Ordering::SeqCst))
    };
    assert_eq!(taps(), [0, 1], "the newest half's");
    second.close();
    assert_eq!(taps(), [1, 1], "the one before it again");
    first.close();
    assert_eq!(taps(), [1, 1], "nobody's");
}

/// A minute.
const LATER: NonZeroU32 = NonZeroU32::new(60_000).expect("not 0");

fn schedule(notices: &Notices) -> Result<ShowAnswer, NoticeError> {
    notices.schedule(1, LATER, &Notice::new("T"), || {})
}

fn end_shown(notices: &Notices) -> Result<Removal, NoticeError> {
    notices.begin_shown_removal(&[1]).finish()
}

fn end_scheduled(notices: &Notices) -> Result<Removal, NoticeError> {
    notices.begin_scheduled_removal(&[1]).finish()
}

/// The numbers of what is on screen and of what is scheduled.
fn counts(center: &FakeCenter) -> (usize, usize) {
    center.read(|state| (state.list.len(), state.scheduled.len()))
}

#[test]
fn a_slot_shows_one_and_schedules_one() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    for _ in 0..2 {
        assert_eq!(show(&notices, true), Ok(ShowAnswer::Shown));
        assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
        assert_eq!(counts(&center), (1, 1));
    }
    center.come_due(0);
    assert_eq!(counts(&center), (1, 0), "in the place of the shown one");
}

#[test]
fn each_removal_leaves_the_other_kind() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    assert_eq!(show(&notices, true), Ok(ShowAnswer::Shown));
    assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
    let [shown, scheduled] =
        center.read(|state| [state.list[0].clone(), state.scheduled[0].clone()]);
    let is_shown = |notice| {
        let id = crate::owners::notice_id(&NAMES, notice).expect("a slot of the plugin's");
        presentation(&posts, Some(id), List) == List
    };
    assert_eq!(end_scheduled(&notices), Ok(Removal::Done));
    assert_eq!(counts(&center), (1, 0));
    assert_eq!((is_shown(&shown), is_shown(&scheduled)), (true, false));
    assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
    let scheduled = center.read(|state| state.scheduled[0].clone());
    assert_eq!(
        end_shown(&notices),
        Ok(Removal::Asked),
        "it can come any time"
    );
    assert_eq!(counts(&center), (0, 1));
    assert_eq!((is_shown(&shown), is_shown(&scheduled)), (false, true));
}

/// Its time came just before the removal: no list has it.
#[test]
fn one_that_comes_due_is_removed_twice() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
    center.read(|state| state.delivery_ms = 999);
    center.come_due(0);
    assert_eq!(end_scheduled(&notices), Ok(Removal::Done), "none waits");
    assert_eq!(end_shown(&notices), Ok(Removal::Asked));
    center.pass_time(999);
    assert_eq!(counts(&center), (1, 0));
    assert_eq!(end_shown(&notices), Ok(Removal::Done), "it was seen");
    assert_eq!(counts(&center), (0, 0));
}

/// An earlier run can have scheduled one, so the first removal of a run proves nothing.
#[test]
fn a_new_run_counts_every_slot_as_scheduled() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    assert_eq!(end_shown(&notices), Ok(Removal::Asked));
    center.pass_time(SECOND_REMOVAL_MS);
    assert_eq!(end_shown(&notices), Ok(Removal::Asked), "it can wait still");
    assert_eq!(end_scheduled(&notices), Ok(Removal::Done));
    center.pass_time(SECOND_REMOVAL_MS - 1);
    assert_eq!(end_shown(&notices), Ok(Removal::Asked), "a moment too soon");
    center.pass_time(1);
    assert_eq!(end_shown(&notices), Ok(Removal::Done));
    assert_eq!(end_shown(&notices), Ok(Removal::Done), "and from then on");
}

/// Its list is from before the second passed, however late it comes.
#[test]
fn a_slow_answer_makes_no_second_removal() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    post(&posts, 1);
    assert_eq!(end(&notices, &[1]), Ok(Removal::Asked));
    center.pass_time(SECOND_REMOVAL_MS / 2);
    center.read(|state| state.holds = Some(Asked::List));
    let second = notices.begin_removal(&[1]);
    center.pass_time(SECOND_REMOVAL_MS);
    center.release();
    assert_eq!(second.finish(), Ok(Removal::Asked));
}

#[test]
fn a_scheduled_one_that_stays_is_an_error() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, Duration::from_millis(1));
    assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
    center.read(|state| state.removals_ignored = usize::MAX);
    assert_eq!(end_scheduled(&notices), Err(NoticeError::NotRemoved));
    center.read(|state| state.holds = Some(Asked::ListScheduled));
    assert_eq!(end_scheduled(&notices), Err(NoticeError::NoAnswer));
}

/// The removals before a schedule have ended what was scheduled, and are none that is owed.
#[test]
fn a_refused_schedule_says_that_they_are_off() {
    for refuse in [
        |state: &mut CenterState| state.status = 1,
        |state: &mut CenterState| state.post_answer = PostAnswer::NotAllowed,
    ] {
        let (center, posts) = fakes();
        let notices = notices(&center, &posts, LONG);
        assert_eq!(end_scheduled(&notices), Ok(Removal::Done));
        center.read(refuse);
        assert_eq!(schedule(&notices), Ok(ShowAnswer::NotificationsOff));
        assert_eq!(show(&notices, true), Ok(ShowAnswer::NotificationsOff));
    }
}

#[test]
fn a_removal_stops_the_schedule_that_waits() {
    for (is_of_its_kind, expected) in [
        (true, Err(NoticeError::Removed)),
        (false, Ok(ShowAnswer::Shown)),
    ] {
        let (center, posts) = fakes();
        center.read(|state| state.holds = Some(Asked::Status));
        let notices = notices(&center, &posts, LONG);
        std::thread::scope(|scope| {
            let scheduled = scope.spawn(|| schedule(&notices));
            center.wait_until(|state| state.asked == [Asked::Status]);
            assert_eq!(
                show(&notices, true),
                Err(NoticeError::NotPosted),
                "one post at once"
            );
            let ended = if is_of_its_kind {
                end_scheduled(&notices)
            } else {
                end_shown(&notices)
            };
            assert!(ended.is_ok());
            center.release();
            assert_eq!(scheduled.join().expect("no panic"), expected);
        });
    }
}

#[test]
fn a_closing_half_schedules_nothing() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    notices.close();
    assert_eq!(schedule(&notices), Err(NoticeError::Closing));
    assert!(center.read(|state| state.posted.is_empty()));
}

#[test]
fn a_quiet_notice_raises_no_banner() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    let mut notice = Notice::new("T");
    notice.has_sound = true;
    for (is_first, is_quiet, expected) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        notice.is_quiet = is_quiet;
        let shown = notices.show(1, is_first, &notice, || {});
        assert_eq!(shown, Ok(ShowAnswer::Shown));
        let details = center.read(|state| state.details.pop().expect("a post"));
        assert_eq!(
            (details.raises_banner, details.has_sound),
            (expected, expected)
        );
    }
}

#[test]
fn the_app_hears_whose_the_taps_are_now() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, Duration::ZERO);
    assert!(notices.hears_taps(), "it sets a missing one");
    center.read(|state| state.delegate = DelegateHolder::App);
    assert!(!notices.hears_taps());
    center.read(|state| {
        state.delegate = DelegateHolder::Ours;
        state.holds = Some(Asked::Delegate);
    });
    assert!(!notices.hears_taps(), "a busy main thread does not say");
}

#[test]
fn the_settings_open_where_there_are_any() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, Duration::ZERO);
    assert_eq!(notices.open_settings(), Ok(false));
    center.read(|state| state.has_settings_page = true);
    assert_eq!(notices.open_settings(), Ok(true));
    center.read(|state| state.holds = Some(Asked::Settings));
    assert_eq!(notices.open_settings(), Err(NoticeError::NoAnswer));
    assert!(notices.has_center());
    center.read(|state| state.is_available = false);
    assert_eq!(notices.open_settings(), Err(NoticeError::NoCenter));
    assert!(!notices.has_center());
}

#[test]
fn every_new_wait_refuses_the_main_thread() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    center.read(|state| state.is_main_thread = true);
    let calls: [fn(&Notices); 5] = [
        |notices| {
            let _ = notices.hears_taps();
        },
        |notices| {
            let _ = notices.open_settings();
        },
        |notices| {
            let _ = schedule(notices);
        },
        |notices| {
            let _ = end_shown(notices);
        },
        |notices| {
            let _ = end_scheduled(notices);
        },
    ];
    for call in calls {
        assert!(catch_unwind(AssertUnwindSafe(|| call(&notices))).is_err());
    }
}

/// The twin of `a_slow_answer_makes_no_second_removal`: its list is from before it could be there.
#[test]
fn a_slow_answer_proves_nothing_of_a_scheduled_one() {
    let (center, posts) = fakes();
    let notices = notices(&center, &posts, LONG);
    assert_eq!(schedule(&notices), Ok(ShowAnswer::Shown));
    assert_eq!(end_scheduled(&notices), Ok(Removal::Done));
    center.pass_time(SECOND_REMOVAL_MS / 2);
    center.read(|state| state.holds = Some(Asked::List));
    let shown = notices.begin_shown_removal(&[1]);
    center.pass_time(SECOND_REMOVAL_MS);
    center.release();
    assert_eq!(shown.finish(), Ok(Removal::Asked));
}

/// An app whose window was closed and opened again: the closed half gave up on a post, the new one
/// clears, and then the system takes the post. Nobody but this crate knows of it.
#[test]
fn a_post_of_a_closed_half_that_was_removed_goes() {
    for is_scheduled in [false, true] {
        let center = Arc::new(FakeCenter::with(|state| {
            state.holds = Some(Asked::Post);
            state.takes_posts_late = true;
            state.delivery_ms = 900;
        }));
        let half = |wait| {
            let notices = testing::notices(&center, NAMES, Arc::new(Silent), wait);
            notices.expect("the center's one plugin")
        };
        let old = half(Duration::from_millis(1));
        let given_up = if is_scheduled {
            schedule(&old)
        } else {
            show(&old, true)
        };
        assert_eq!(given_up, Err(NoticeError::NotPosted));
        old.close();
        let new = half(LONG);
        for removal in [end_scheduled(&new), end_shown(&new)] {
            assert!(removal.is_ok());
        }
        center.release();
        center.pass_time(SECOND_REMOVAL_MS);
        assert_eq!(counts(&center), (0, 0), "{is_scheduled}");
    }
}

/// What a newer post took the place of is not removed under its name.
#[test]
fn a_late_post_leaves_a_newer_one() {
    let (center, posts) = fakes();
    center.read(|state| {
        state.holds = Some(Asked::Post);
        state.takes_posts_late = true;
    });
    let giving_up = notices(&center, &posts, Duration::from_millis(1));
    assert_eq!(show(&giving_up, true), Err(NoticeError::NotPosted));
    assert!(end_shown(&giving_up).is_ok());
    center.read(|state| state.takes_posts_late = false);
    assert_eq!(show(&giving_up, true), Err(NoticeError::NotPosted));
    center.release();
    center.pass_time(SECOND_REMOVAL_MS);
    assert_eq!(counts(&center), (1, 0));
}

/// The main thread is busy until the time of a show is over that had let a scheduled one come: its
/// caller has told of a failure by then, or does soon.
#[test]
fn a_show_whose_time_is_over_hands_nothing_over() {
    let (center, posts) = fakes();
    center.read(|state| {
        state.passes_time_in_pauses = true;
        state.delivery_ms = 20;
    });
    let notices = notices(&center, &posts, Duration::from_millis(40));
    let after_ms = NonZeroU32::new(2_000).expect("not 0");
    let taken = notices.schedule(1, after_ms, &Notice::new("old"), || {});
    assert_eq!(taken, Ok(ShowAnswer::Shown));
    center.pass_time(2_000);
    let unscheduled = notices.begin_scheduled_removal(&[1]).finish();
    assert_eq!(unscheduled, Ok(Removal::Done));
    center.read(|state| state.holds = Some(Asked::Delegate));
    // The looks and the settings take a part of the 50 ms, and the delegate all of the rest.
    center.read(|state| state.answers_after = Some(Duration::from_millis(10)));
    let shown = notices.show(1, true, &Notice::new("new"), || {});
    assert_eq!(shown, Err(NoticeError::NoAnswer));
    assert_eq!(center.read(|state| state.posted.len()), 1, "the old one");
}
