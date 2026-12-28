//! Who is asked about a notification, and who answers for the center.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    Arrival, DelegateHolder, MAX_NOTICE_OWNERS, NoticeOwner, Owners, Presentation, RegisterError,
    Registration, Tap, run_number,
};
use crate::names::Names;
use crate::notices::{Kind, Notice, NoticeId, Posts, Scope, ShowAnswer};
use crate::testing::{FakeCenter, FakeNotice, LONG, notices};

const FIRST: Names = Names::new("dev.framebind.first.", 4);
const SECOND: Names = Names::new("dev.framebind.second.", 24);

/// What an owner was asked, in order.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Arrival(usize, bool),
    Tap(usize),
}

/// An owner that notes what it hears and always gives one answer.
struct Noting {
    heard: Mutex<Vec<Heard>>,
    answer: Presentation,
}

impl Noting {
    fn new(answer: Presentation) -> Arc<Noting> {
        Arc::new(Noting {
            heard: Mutex::default(),
            answer,
        })
    }

    fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut self.heard.lock().expect("no panic under it"))
    }
}

impl NoticeOwner for Noting {
    fn present(&self, arrival: Arrival) -> Presentation {
        let heard = Heard::Arrival(arrival.slot, arrival.raises_banner);
        self.heard.lock().expect("no panic under it").push(heard);
        self.answer
    }

    fn tapped(&self, tap: Tap) {
        let mut heard = self.heard.lock().expect("no panic under it");
        heard.push(Heard::Tap(tap.slot));
    }
}

fn register(owners: &Owners, names: Names, owner: &Arc<Noting>) -> Arc<Posts> {
    half(owners, names, owner).0
}

/// A half of the plugin of `names`: its posts, and its place among the owners.
fn half(owners: &Owners, names: Names, owner: &Arc<Noting>) -> (Arc<Posts>, Registration) {
    let owner = Arc::clone(owner) as Arc<dyn NoticeOwner>;
    owners.register(names, owner).expect("there is room")
}

/// A post in `slot` that nothing ended, as it arrives.
fn posted(names: &Names, posts: &Posts, slot: usize) -> FakeNotice {
    let id = posts.begin(slot, posts.ends(slot)).expect("a post");
    FakeNotice::of(names, id, true)
}

#[test]
fn an_identifier_with_no_owner_shows_nothing() {
    let owners = Owners::new();
    let owner = Noting::new(Presentation::ListAndBanner);
    let foreign = [
        FakeNotice::named("the app's own"),
        FakeNotice::named("dev.framebind.first.4"),
        FakeNotice::named("dev.framebind.second.0"),
        FakeNotice::named("dev.framebind.first."),
        FakeNotice::named(""),
    ];
    for notice in &foreign {
        assert_eq!(
            owners.presentation_of(notice),
            Presentation::Nothing,
            "nobody registered"
        );
        owners.tapped(notice);
    }
    register(&owners, FIRST, &owner);
    for notice in &foreign {
        assert_eq!(owners.presentation_of(notice), Presentation::Nothing);
        owners.tapped(notice);
    }
    assert_eq!(owner.take(), [], "it hears of none");
}

/// Two owners in the order that `is_first_ahead` says, and what each hears and shows.
fn both_hear_their_own(is_first_ahead: bool) {
    let owners = Owners::new();
    let first = Noting::new(Presentation::List);
    let second = Noting::new(Presentation::ListAndBanner);
    let (first_posts, second_posts) = if is_first_ahead {
        let posts = register(&owners, FIRST, &first);
        (posts, register(&owners, SECOND, &second))
    } else {
        let posts = register(&owners, SECOND, &second);
        (register(&owners, FIRST, &first), posts)
    };
    let of_first = posted(&FIRST, &first_posts, 3);
    let of_second = posted(&SECOND, &second_posts, 23);
    assert_eq!(owners.presentation_of(&of_first), Presentation::List);
    assert_eq!(
        owners.presentation_of(&of_second),
        Presentation::ListAndBanner
    );
    owners.tapped(&of_second);
    owners.tapped(&of_first);
    assert_eq!(first.take(), [Heard::Arrival(3, true), Heard::Tap(3)]);
    assert_eq!(second.take(), [Heard::Arrival(23, true), Heard::Tap(23)]);
}

#[test]
fn two_owners_get_only_their_own() {
    both_hear_their_own(true);
}

#[test]
fn the_order_of_owners_changes_nothing() {
    both_hear_their_own(false);
}

#[test]
fn an_end_of_one_plugin_leaves_the_other() {
    let owners = Owners::new();
    let owner = Noting::new(Presentation::List);
    let first_posts = register(&owners, FIRST, &owner);
    let second_posts = register(&owners, SECOND, &owner);
    let of_first = posted(&FIRST, &first_posts, 0);
    let of_second = posted(&SECOND, &second_posts, 0);
    first_posts.end(&[0, 1, 2, 3]);
    assert_eq!(owners.presentation_of(&of_first), Presentation::Nothing);
    assert_eq!(owners.presentation_of(&of_second), Presentation::List);
}

#[test]
fn a_fifth_owner_is_refused() {
    const PREFIXES: [&str; 5] = [
        "dev.framebind.a.",
        "dev.framebind.b.",
        "dev.framebind.c.",
        "dev.framebind.d.",
        "dev.framebind.e.",
    ];
    let owners = Owners::new();
    let owner = Noting::new(Presentation::List);
    let posts: Vec<_> = PREFIXES[..MAX_NOTICE_OWNERS]
        .iter()
        .map(|prefix| register(&owners, Names::new(prefix, 1), &owner))
        .collect();
    let fifth = Names::new(PREFIXES[4], 1);
    let refused = owners.register(fifth, Arc::clone(&owner) as _);
    assert_eq!(refused.err(), Some(RegisterError::TooManyOwners));
    let of_fifth = FakeNotice::named("dev.framebind.e.0");
    assert_eq!(owners.presentation_of(&of_fifth), Presentation::Nothing);
    // The four stay, and one of them can register again.
    register(&owners, Names::new(PREFIXES[0], 1), &owner);
    let of_fourth = posted(&Names::new(PREFIXES[3], 1), &posts[3], 0);
    assert_eq!(owners.presentation_of(&of_fourth), Presentation::List);
}

/// An app can make its halves more than once, one for each window.
#[test]
fn a_second_half_shares_the_posts() {
    let owners = Owners::new();
    let (old, new) = (
        Noting::new(Presentation::List),
        Noting::new(Presentation::ListAndBanner),
    );
    let old_posts = register(&owners, FIRST, &old);
    let before = posted(&FIRST, &old_posts, 1);
    let new_posts = register(&owners, FIRST, &new);
    assert!(Arc::ptr_eq(&old_posts, &new_posts));
    assert_eq!(owners.presentation_of(&before), Presentation::ListAndBanner);
    assert_eq!(old.take(), []);
    new_posts.end(&[1]);
    assert_eq!(
        owners.presentation_of(&before),
        Presentation::Nothing,
        "either half ends it"
    );
}

#[test]
fn a_closed_half_hears_nothing_more() {
    let owners = Owners::new();
    let [first, second, third] = [(); 3].map(|()| Noting::new(Presentation::List));
    let (_, of_first) = half(&owners, FIRST, &first);
    let (_, of_second) = half(&owners, FIRST, &second);
    let (_, of_third) = half(&owners, FIRST, &third);
    let notice = FakeNotice::named("dev.framebind.first.2");
    let heard_by = || {
        owners.tapped(&notice);
        [&first, &second, &third].map(|owner| owner.take().len())
    };
    assert_eq!(heard_by(), [0, 0, 1], "the newest");
    owners.withdraw(&of_second);
    assert_eq!(heard_by(), [0, 0, 1], "one in between closed");
    owners.withdraw(&of_third);
    assert_eq!(heard_by(), [1, 0, 0], "the one before gets them back");
    owners.withdraw(&of_third);
    assert_eq!(heard_by(), [1, 0, 0], "a second close changes nothing");
    owners.withdraw(&of_first);
    assert_eq!(heard_by(), [0, 0, 0]);
}

/// The registry keeps no owner alive: one whose half was dropped unclosed goes too.
#[test]
fn a_dropped_half_hears_nothing_more() {
    let owners = Owners::new();
    let kept = Noting::new(Presentation::List);
    register(&owners, FIRST, &kept);
    let dropped = Noting::new(Presentation::ListAndBanner);
    let (posts, registration) = half(&owners, FIRST, &dropped);
    let notice = posted(&FIRST, &posts, 0);
    assert_eq!(owners.presentation_of(&notice), Presentation::ListAndBanner);
    drop(registration);
    assert_eq!(Arc::strong_count(&dropped), 1);
    drop(dropped);
    assert_eq!(owners.presentation_of(&notice), Presentation::List);
    drop(kept);
    assert_eq!(owners.presentation_of(&notice), Presentation::Nothing);
    register(&owners, FIRST, &Noting::new(Presentation::List));
    assert_eq!(
        owners.lock()[0].owners.len(),
        1,
        "what is gone is forgotten"
    );
}

#[test]
#[should_panic(expected = "a plugin registers one number of names")]
fn a_plugin_has_one_number_of_names() {
    let owners = Owners::new();
    let owner = Noting::new(Presentation::List);
    register(&owners, Names::new("dev.framebind.first.", 4), &owner);
    register(&owners, Names::new("dev.framebind.first.", 5), &owner);
}

#[test]
fn an_owner_is_not_asked_about_an_ended_one() {
    let owners = Owners::new();
    let owner = Noting::new(Presentation::ListAndBanner);
    let posts = register(&owners, FIRST, &owner);
    let notice = posted(&FIRST, &posts, 2);
    posts.end(&[2]);
    assert_eq!(owners.presentation_of(&notice), Presentation::Nothing);
    let of_an_earlier_run = NoticeId {
        slot: 2,
        run: posts.run() - 1,
        number: 9,
        kind: Kind::Shown,
        due: None,
    };
    let left = FakeNotice::of(&FIRST, of_an_earlier_run, true);
    assert_eq!(owners.presentation_of(&left), Presentation::Nothing);
    let with_no_number = FakeNotice::named("dev.framebind.first.2");
    assert_eq!(
        owners.presentation_of(&with_no_number),
        Presentation::Nothing
    );
    assert_eq!(owner.take(), []);
    // A tap is told all the same: an app that a tap starts posted it in an earlier run.
    owners.tapped(&left);
    assert_eq!(owner.take(), [Heard::Tap(2)]);
}

/// An owner that ends its notification while it answers, as a lock on another thread does.
struct Ending(Mutex<Option<Arc<Posts>>>);

impl NoticeOwner for Ending {
    fn present(&self, arrival: Arrival) -> Presentation {
        let posts = self.0.lock().expect("no panic under it").take();
        posts.expect("asked once").end(&[arrival.slot]);
        Presentation::ListAndBanner
    }

    fn present_left(&self, arrival: Arrival) -> Presentation {
        self.present(arrival)
    }

    fn tapped(&self, _tap: Tap) {}
}

#[test]
fn an_end_during_the_answer_shows_nothing() {
    let owners = Owners::new();
    let owner = Arc::new(Ending(Mutex::default()));
    let half = owners.register(FIRST, Arc::clone(&owner) as _);
    let (posts, _registration) = half.expect("there is room");
    let notice = posted(&FIRST, &posts, 0);
    *owner.0.lock().expect("no panic under it") = Some(posts);
    assert_eq!(owners.presentation_of(&notice), Presentation::Nothing);
}

/// An owner that calls back into the crate: it is asked with no lock held.
struct Registering(Mutex<Option<Arc<Owners>>>);

impl NoticeOwner for Registering {
    fn present(&self, _arrival: Arrival) -> Presentation {
        let owners = self.0.lock().expect("no panic under it").take();
        let owner = Noting::new(Presentation::List);
        register(&owners.expect("asked once"), SECOND, &owner);
        Presentation::List
    }

    fn tapped(&self, _tap: Tap) {}
}

#[test]
fn an_owner_may_call_back() {
    let owners = Arc::new(Owners::new());
    let owner = Arc::new(Registering(Mutex::new(Some(Arc::clone(&owners)))));
    let half = owners.register(FIRST, owner);
    let (posts, _registration) = half.expect("there is room");
    let notice = posted(&FIRST, &posts, 0);
    let (done_to, done) = std::sync::mpsc::channel();
    let asking = Arc::clone(&owners);
    std::thread::spawn(move || done_to.send(asking.presentation_of(&notice)));
    assert_eq!(done.recv_timeout(LONG), Ok(Presentation::List));
}

struct Panicking;

impl NoticeOwner for Panicking {
    fn present(&self, _arrival: Arrival) -> Presentation {
        panic!("an owner's fault");
    }

    fn tapped(&self, _tap: Tap) {
        panic!("an owner's fault");
    }
}

#[test]
fn an_owner_that_panics_still_answers() {
    let owners = Owners::new();
    let half = owners.register(FIRST, Arc::new(Panicking));
    let (posts, _registration) = half.expect("there is room");
    let notice = posted(&FIRST, &posts, 0);
    assert_eq!(owners.presentation_of(&notice), Presentation::Nothing);
    owners.tapped(&notice);
    // The next owner is asked as before.
    let owner = Noting::new(Presentation::List);
    let posts = register(&owners, SECOND, &owner);
    assert_eq!(
        owners.presentation_of(&posted(&SECOND, &posts, 0)),
        Presentation::List
    );
}

fn show(center: &Arc<FakeCenter>, is_first: bool) {
    let owner = Noting::new(Presentation::List);
    let notices = notices(center, FIRST, owner, LONG).expect("there is room");
    assert_eq!(
        notices.show(0, is_first, &Notice::new("T"), || {}),
        Ok(ShowAnswer::Shown)
    );
}

#[test]
fn an_apps_delegate_is_left_in_place() {
    let holder = |center: &FakeCenter| center.read(|state| state.delegate);
    let center = Arc::new(FakeCenter::with(|state| {
        state.delegate = DelegateHolder::App
    }));
    show(&center, true);
    assert_eq!(holder(&center), DelegateHolder::App);
    let of_first = FakeNotice::named("dev.framebind.first.0");
    assert_eq!(center.arrive(&of_first), Presentation::Nothing);
    let center = Arc::new(FakeCenter::new());
    show(&center, false);
    assert_eq!(holder(&center), DelegateHolder::Nobody, "a later show");
    show(&center, true);
    assert_eq!(holder(&center), DelegateHolder::Ours);
}

#[test]
fn a_run_has_a_number_of_its_own() {
    let run = run_number();
    assert_ne!(run, 0);
    // Foundation reads it back as a signed number.
    assert!(i64::try_from(run).is_ok());
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = u64::try_from(now.expect("after 1970").as_millis()).expect("a time");
    assert!((run >> 20).abs_diff(now) < 10_000, "its start");
    assert_eq!(run & 0xf_ffff, u64::from(std::process::id()) & 0xf_ffff);
}

/// A notification that an earlier run of the app left, which is still to come.
fn left(posts: &Posts, kind: Kind) -> FakeNotice {
    let id = NoticeId {
        slot: 2,
        run: posts.run() - 1,
        number: 9,
        kind,
        due: None,
    };
    FakeNotice::of(&FIRST, id, true)
}

/// An owner that schedules, and plays a sound.
struct Scheduling;

impl NoticeOwner for Scheduling {
    fn present(&self, _arrival: Arrival) -> Presentation {
        Presentation::List
    }

    fn present_left(&self, _arrival: Arrival) -> Presentation {
        Presentation::ListAndBanner
    }

    fn plays_sound(&self) -> bool {
        true
    }

    fn tapped(&self, _tap: Tap) {}
}

/// What an earlier run scheduled shows, until this run removes what its slot has of the kind.
#[test]
fn an_owner_decides_about_an_earlier_run() {
    for kind in [Kind::Shown, Kind::Scheduled] {
        let owners = Owners::new();
        let half = owners.register(FIRST, Arc::new(Scheduling));
        let (posts, _registration) = half.expect("there is room");
        let left = left(&posts, kind);
        let other = match kind {
            Kind::Shown => Scope::Scheduled,
            Kind::Scheduled => Scope::Shown,
        };
        posts.end_in(&[2], other);
        posts.end_in(&[1], Scope::Both);
        assert_eq!(owners.presentation_of(&left), Presentation::ListAndBanner);
        posts.end_in(&[2], Scope::Both);
        assert_eq!(owners.presentation_of(&left), Presentation::Nothing);
        // One with no number of a run is nobody's post.
        let no_number = FakeNotice::named("dev.framebind.first.3");
        assert_eq!(owners.presentation_of(&no_number), Presentation::Nothing);
    }
}

/// An owner that says nothing of it shows none.
#[test]
fn an_earlier_run_shows_nothing_as_a_rule() {
    let owners = Owners::new();
    let owner = Noting::new(Presentation::ListAndBanner);
    let posts = register(&owners, FIRST, &owner);
    let left = left(&posts, Kind::Scheduled);
    assert_eq!(owners.presentation_of(&left), Presentation::Nothing);
}

/// The user is asked once for the whole app, whichever plugin asks.
#[test]
fn a_question_asks_for_what_all_need() {
    let center = Arc::new(FakeCenter::new());
    let quiet = Noting::new(Presentation::List);
    let quiet = notices(&center, FIRST, quiet, LONG).expect("there is room");
    let asks_for_sound = || {
        quiet.request_authorization(Box::new(|_| {}));
        center.read(|state| state.asked_for_sound)
    };
    assert!(!asks_for_sound());
    let loud = notices(&center, SECOND, Arc::new(Scheduling), LONG).expect("there is room");
    assert!(asks_for_sound());
    loud.close();
    assert!(!asks_for_sound(), "a closed one needs nothing");
}

#[test]
fn a_tap_has_its_checked_place() {
    /// Notes the place of each tap.
    #[derive(Default)]
    struct Places(Mutex<Vec<Option<u32>>>);

    impl NoticeOwner for Places {
        fn present(&self, _arrival: Arrival) -> Presentation {
            Presentation::List
        }

        fn tapped(&self, tap: Tap) {
            self.0.lock().expect("no panic under it").push(tap.place);
        }
    }

    let owners = Owners::new();
    let owner = Arc::new(Places::default());
    let _half = owners.register(FIRST, Arc::clone(&owner) as _);
    for place in [None, Some(0), Some(u64::from(u32::MAX)), Some(1 << 32)] {
        let notice = FakeNotice::named("dev.framebind.first.0");
        owners.tapped(&notice.with_number("dev.framebind.first.place", place));
    }
    let places = std::mem::take(&mut *owner.0.lock().expect("no panic under it"));
    assert_eq!(places, [None, Some(0), Some(u32::MAX), None]);
}

#[test]
fn a_removal_during_the_answer_hides_an_earlier_run() {
    let owners = Owners::new();
    let owner = Arc::new(Ending(Mutex::default()));
    let half = owners.register(FIRST, Arc::clone(&owner) as _);
    let (posts, _registration) = half.expect("there is room");
    let left = left(&posts, Kind::Scheduled);
    *owner.0.lock().expect("no panic under it") = Some(posts);
    assert_eq!(owners.presentation_of(&left), Presentation::Nothing);
}
