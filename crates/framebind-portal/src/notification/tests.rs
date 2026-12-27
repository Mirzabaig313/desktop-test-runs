//! What the plugin's own parameters keep apart, and what a half can rely on: one show of a slot at
//! a time, the second removal, and no connection at rest where it asked for that.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use zbus::message::Message;

use super::desktop::Desktop;
use super::names::program_name;
use super::slots::{LateWait, REMOVAL_HOLD_MS};
use super::testing::{desktop, lose_connection, notices};
use super::{ConnectionLife, Notice, Notices, Priority, RemovalAnswer, ShowAnswer, plain};
use crate::connection::Bus;

/// The private bus of this crate's integration tests.
#[path = "../../tests/fixture/mod.rs"]
pub(super) mod fixture;

use fixture::{Peer, PortalService, TestBus, bounded, lock};

fn posts_of<const SLOTS: usize>(prefix: &'static str) -> Notices<SLOTS> {
    notices(desktop(Bus::Session, "my app"), prefix, drop)
}

fn posts_on(bus: Bus) -> Notices<4> {
    notices(desktop(bus, "app"), "test", drop)
}

/// A call that the portal got.
struct Got {
    method: String,
    name: String,
    caller: String,
    at: Instant,
}

/// A portal that notes each call. It answers a post at once, or when the test says so.
struct Portal {
    calls: Arc<Mutex<Vec<Got>>>,
    holds: Arc<AtomicBool>,
    held: mpsc::Receiver<Message>,
    service: PortalService,
}

impl Portal {
    fn serve(bus: &TestBus) -> Portal {
        let (calls, holds) = (Arc::default(), Arc::new(AtomicBool::new(false)));
        let (noted, is_holding) = (Arc::clone(&calls), Arc::clone(&holds));
        let (held_to, held) = mpsc::channel();
        let service = PortalService::serve(&bus.address, async move |connection, message| {
            let header = message.header();
            let method = header.member().expect("a call has one").to_string();
            let body = message.body();
            let post = body.deserialize::<(String, Keys<'_>)>().map(|(id, _)| id);
            let name = post.or_else(|_| body.deserialize::<String>());
            let is_post = method == "AddNotification";
            let got = Got {
                method,
                name: name.expect("a published call"),
                caller: header.sender().expect("the bus names it").to_string(),
                at: Instant::now(),
            };
            lock::<Vec<Got>>(&noted).push(got);
            if is_post && is_holding.load(Ordering::SeqCst) {
                let _ = held_to.send(message.clone());
                return;
            }
            let _ = connection.reply(&header, &()).await;
        });
        Portal {
            calls,
            holds,
            held,
            service,
        }
    }

    /// The names of the removals it got since the last look.
    fn take_removals(&self) -> Vec<String> {
        let calls = std::mem::take(&mut *lock(&self.calls));
        let removals = calls
            .into_iter()
            .filter(|got| got.method != "AddNotification");
        removals.map(|got| got.name).collect()
    }
}

type Keys<'a> = std::collections::HashMap<String, zbus::zvariant::Value<'a>>;

fn show(notices: &Notices<4>, slot: usize) -> ShowAnswer<4> {
    notices.show(slot, &Notice::new(plain("T"), Priority::Normal))
}

fn is_shown(answer: &ShowAnswer<4>) -> bool {
    matches!(answer, ShowAnswer::Shown)
}

#[test]
fn a_name_starts_with_the_plugins_prefix() {
    let live = posts_of::<4>("framebind-live-update");
    // What earlier versions of the Live Updates plugin left is found by this name alone.
    assert_eq!(live.notification_id(3), "framebind-live-update-my_app-3");
    let other = posts_of::<24>("framebind-notice");
    assert_eq!(other.notification_id(23), "framebind-notice-my_app-23");
}

#[test]
fn a_program_with_no_id_is_named_by_its_file() {
    assert_eq!(Desktop::here().program, program_name());
    let program = std::env::current_exe().expect("a test has a program");
    let program = program.file_name().expect("a file").to_string_lossy();
    // cargo names it with letters, digits, `_` and `-` only.
    let own = Notices::<4>::new("test", ConnectionLife::WhileShown, drop);
    assert_eq!(own.notification_id(2), format!("test-{program}-2"));
}

#[test]
fn slots_of_two_plugins_share_nothing() {
    let live = posts_of::<4>("framebind-live-update");
    let other = posts_of::<24>("framebind-notice");
    let names = (0..4).map(|slot| live.notification_id(slot));
    let names = names.chain((0..24).map(|slot| other.notification_id(slot)));
    assert_eq!(names.collect::<HashSet<_>>().len(), 28);

    let (live, other) = (&live.link, &other.link);
    for slot in [0, 23] {
        other.begin_post(slot);
    }
    let wait = LateWait::begin(other, 0).expect("it is open");
    assert!(!live.may_show(0) && !live.is_unanswered(0));
    assert_eq!(live.removal_hold(0), Duration::ZERO);
    assert_eq!(live.take_posts(&[0, 1, 2, 3]).may_show, [false; 4]);
    live.close();
    assert!(!other.is_closing());
    drop(wait);
    let all: Vec<usize> = (0..24).collect();
    let taken = other.take_posts(&all).may_show;
    let posted = all.into_iter().filter(|slot| taken[*slot]);
    assert_eq!(posted.collect::<Vec<_>>(), [0, 23]);
}

#[test]
fn a_removal_of_no_slot_has_nothing_to_do() {
    let notices = posts_on(Bus::Session);
    assert_eq!(notices.remove(2..2), RemovalAnswer::NothingToRemove);
    assert_eq!(notices.remove_each(&[]), RemovalAnswer::NothingToRemove);
}

#[test]
#[should_panic(expected = "the half has no such slot")]
fn a_show_past_the_last_slot_panics() {
    let _ = show(&posts_on(Bus::Session), 4);
}

#[test]
#[should_panic(expected = "the half has no such slot")]
fn a_removal_past_the_last_slot_panics() {
    let _ = posts_on(Bus::Session).remove(3..5);
}

#[test]
#[should_panic(expected = "the half has no such slot")]
fn a_removal_of_each_past_the_last_slot_panics() {
    let _ = posts_on(Bus::Session).remove_each(&[0, 4]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_with_gaps_is_one_call() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = posts_on(bus.bus());
    for slot in 0..4 {
        assert!(is_shown(&show(&notices, slot)));
    }
    portal.take_removals();
    let RemovalAnswer::Asked(second) = notices.remove_each(&[3, 0, 1]) else {
        panic!("the portal answers");
    };
    let mut removed = portal.take_removals();
    removed.sort();
    assert_eq!(removed, ["test-app-0", "test-app-1", "test-app-3"]);
    // Its second one is for the same slots.
    notices.link.age_removals();
    assert_eq!(notices.remove_again(second), RemovalAnswer::Done);
    assert_eq!(portal.take_removals().len(), 3);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_show_beside_a_show_of_its_slot_fails() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = Arc::new(posts_on(bus.bus()));
    portal.holds.store(true, Ordering::SeqCst);
    let shows = Arc::clone(&notices);
    let first = std::thread::spawn(move || is_shown(&show(&shows, 0)));
    let post = portal.held.recv_timeout(fixture::LONG).expect("the post");
    portal.holds.store(false, Ordering::SeqCst);
    assert!(matches!(show(&notices, 0), ShowAnswer::Failed));
    assert!(is_shown(&show(&notices, 1)), "another slot is free");
    bounded(portal.service.connection().reply(&post.header(), &())).expect("it is answered");
    assert!(first.join().expect("the first show"));
    assert!(is_shown(&show(&notices, 0)), "it is free again");
    assert_eq!(
        lock(&portal.calls).len(),
        3,
        "the refused one posted nothing"
    );
}

/// The desktop could have no number for the post, and would forget its name for good.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_beside_a_show_of_its_slot_fails() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = Arc::new(posts_on(bus.bus()));
    portal.holds.store(true, Ordering::SeqCst);
    let shows = Arc::clone(&notices);
    let first = std::thread::spawn(move || is_shown(&show(&shows, 0)));
    let post = portal.held.recv_timeout(fixture::LONG).expect("the post");
    assert_eq!(notices.remove(0..2), RemovalAnswer::Failed);
    assert_eq!(portal.take_removals(), ["test-app-1"], "the other one went");
    bounded(portal.service.connection().reply(&post.header(), &())).expect("it is answered");
    assert!(first.join().expect("the first show"));
    assert!(matches!(notices.remove(0..1), RemovalAnswer::Asked(_)));
    assert_eq!(portal.take_removals(), ["test-app-0"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_beside_a_show_goes_out_at_the_close() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = Arc::new(posts_on(bus.bus()));
    portal.holds.store(true, Ordering::SeqCst);
    let shows = Arc::clone(&notices);
    let first = std::thread::spawn(move || is_shown(&show(&shows, 0)));
    let post = portal.held.recv_timeout(fixture::LONG).expect("the post");
    notices.close();
    assert!(matches!(notices.remove(0..1), RemovalAnswer::Asked(_)));
    assert_eq!(portal.take_removals(), ["test-app-0"]);
    bounded(portal.service.connection().reply(&post.header(), &())).expect("it is answered");
    assert!(first.join().expect("the first show"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_lost_connection_is_one_that_was_held() {
    let bus = TestBus::start();
    let _portal = Portal::serve(&bus);
    let notices = posts_on(bus.bus());
    assert!(!bounded(lose_connection(&notices)), "there is none");
    assert!(is_shown(&show(&notices, 0)));
    assert!(bounded(lose_connection(&notices)));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_connection_stays_after_a_post() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let own = Desktop {
        connection_life: ConnectionLife::PerCall,
        ..desktop(bus.bus(), "app")
    };
    let notices: Notices<4> = notices(own, "test", drop);
    let peer = Peer::join(&bus);
    assert!(is_shown(&show(&notices, 0)));
    let caller = lock(&portal.calls)[0].caller.clone();
    assert_eq!(peer.count_left(&[caller]), 0);
    // The age of the post outlives the connection.
    assert!(matches!(notices.remove(0..1), RemovalAnswer::Asked(_)));
    let calls = lock(&portal.calls);
    let hold = Duration::from_millis(REMOVAL_HOLD_MS.into());
    let waited = calls[1].at.duration_since(calls[0].at);
    assert!(waited >= hold, "{waited:?}");
    assert_eq!(peer.count_left(&[calls[1].caller.clone()]), 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_second_removal_skips_newer_posts() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = posts_on(bus.bus());
    assert!(is_shown(&show(&notices, 0)) && is_shown(&show(&notices, 1)));
    let RemovalAnswer::Asked(second) = notices.remove(0..2) else {
        panic!("the portal answers");
    };
    assert_eq!(portal.take_removals(), ["test-app-0", "test-app-1"]);
    assert!(is_shown(&show(&notices, 0)));
    notices.link.age_removals();
    assert_eq!(notices.remove_again(second), RemovalAnswer::Done);
    assert_eq!(portal.take_removals(), ["test-app-1"]);
    // One with newer posts alone asks for nothing.
    let RemovalAnswer::Asked(second) = notices.remove(0..1) else {
        panic!("the portal answers");
    };
    assert!(is_shown(&show(&notices, 0)));
    portal.take_removals();
    let again = notices.remove_again(second);
    assert_eq!(again, RemovalAnswer::NothingToRemove);
    assert!(portal.take_removals().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_second_removal_that_comes_early_is_a_first() {
    let bus = TestBus::start();
    let _portal = Portal::serve(&bus);
    let notices = posts_on(bus.bus());
    let RemovalAnswer::Asked(second) = notices.remove(0..4) else {
        panic!("the portal answers");
    };
    let RemovalAnswer::Asked(second) = notices.remove_again(second) else {
        panic!("a post can still come");
    };
    notices.link.age_removals();
    assert_eq!(notices.remove_again(second), RemovalAnswer::Done);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_second_removal_with_no_portal_fails() {
    let bus = TestBus::start();
    let portal = Portal::serve(&bus);
    let notices = posts_on(bus.bus());
    let RemovalAnswer::Asked(second) = notices.remove(0..1) else {
        panic!("the portal answers");
    };
    notices.link.age_removals();
    drop(portal);
    assert_eq!(notices.remove_again(second), RemovalAnswer::Failed);
    assert_eq!(notices.remove(0..1), RemovalAnswer::Failed, "it is owed");
    // Another slot was asked for nothing.
    assert_eq!(notices.remove(1..2), RemovalAnswer::NothingToRemove);
    let portal = Portal::serve(&bus);
    assert_eq!(notices.remove(0..1), RemovalAnswer::Done);
    assert_eq!(portal.take_removals(), ["test-app-0"]);
}
