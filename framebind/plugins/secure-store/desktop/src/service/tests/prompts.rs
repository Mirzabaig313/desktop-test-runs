//! The windows of the service: which call runs one, and how each ends.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{ErrorCode, Kept, SecretKeeper};
use zbus::message::Message;
use zbus::zvariant::{OwnedObjectPath, Value};

use super::fake::{FakeKeyring, Prompting, Ring, Wrong};
use super::fixture::{LONG, Peer, TestBus, bounded, lock};
use super::{
    APP, Bounds, PATIENT, SHORT_MS, code, driver, found, get, keeper, put, served, served_within,
    unlock, unlock_answer,
};
use crate::service::items::Keyring;
use crate::service::line::{BUS, Failure};
use crate::service::prompt::Watched;
use crate::service::stop::Stop;

/// Lets a prompt run for a short time.
const SHORT_PROMPT: Bounds = Bounds {
    prompt_ms: SHORT_MS,
    ..PATIENT
};

fn locked(mut ring: Ring) -> Ring {
    ring.plant(0, APP, "token", b"kept");
    ring.lock_all(true);
    ring
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_new_item_with_a_silent_prompt_is_stored() {
    let (_bus, keyring, keeper) = served(Ring::keepassxc());
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"new"]);
    assert_eq!(keeper.delete("token"), Ok(true));
    assert_eq!(keyring.with(|ring| ring.shown.len()), 2);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_new_item_whose_prompt_waits_is_locked_and_dismissed() {
    let mut ring = Ring::keepassxc();
    ring.prompting = Prompting::Waiting;
    ring.plant(0, APP, "old", b"kept");
    let (_bus, keyring, keeper) = served_within(ring, SHORT_PROMPT);
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Locked));
    assert_eq!(keyring.with(|ring| ring.dismissed), 1);
    assert_eq!(keeper.delete("old"), Err(ErrorCode::Locked));
    assert_eq!(keyring.with(|ring| ring.dismissed), 2);
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"kept"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_prompt_accepted_at_its_dismissal_has_stored() {
    let mut ring = Ring::keepassxc();
    ring.prompting = Prompting::AcceptedAtTheDismissal;
    let (_bus, keyring, keeper) = served_within(ring, SHORT_PROMPT);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"new"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_dismissed_prompt_is_refused() {
    let mut ring = Ring::keepassxc();
    ring.prompting = Prompting::Dismissed;
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Refused));
    keyring.with(|ring| ring.lock_all(true));
    let driver = driver(keeper);
    assert_eq!(
        unlock_answer(&unlock(&driver)),
        Err(code(ErrorCode::Refused))
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn unlock_opens_every_collection_and_item() {
    let mut ring = locked(Ring::keepassxc());
    ring.add_collection("second", true);
    ring.grants_each = true;
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::Locked));
    let link = Arc::clone(keeper.share.link());
    let driver = driver(keeper);
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
    let again = super::ServiceKeeper::over(super::app(APP), &link, PATIENT);
    assert_eq!(get(&again, "token"), found(b"kept"));
    assert_eq!(
        keyring.with(|ring| ring.shown.len()),
        3,
        "one window for each collection, one for the item"
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn unlock_of_an_open_keyring_shows_nothing() {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"kept");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(unlock_answer(&unlock(&driver(keeper))), Ok(()));
    assert!(keyring.with(|ring| ring.shown.is_empty()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn what_stays_locked_is_said_by_unlock() {
    let mut ring = locked(Ring::gnome());
    // The keyring locks itself again behind the window.
    ring.behind("Prompt", |ring| ring.lock_all(true));
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(
        unlock_answer(&unlock(&driver(keeper))),
        Err(code(ErrorCode::Locked))
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_default_collection_is_locked_until_unlock() {
    let mut nothing = Ring::gnome();
    nothing.collections.clear();
    nothing.default = None;
    let mut no_default = Ring::gnome();
    no_default.default = None;
    for ring in [nothing, no_default] {
        let (bus, keyring, first) = served(ring);
        assert_eq!(put(&first, "token", b"new"), Err(ErrorCode::Locked));
        assert_eq!(unlock_answer(&unlock(&driver(first))), Ok(()));
        assert_eq!(put(&keeper(&bus), "token", b"new"), Ok(()));
        let made = keyring.with(|ring| ring.collections.pop());
        assert_eq!(made.map(|one| one.items.len()), Some(1));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_cancel_sends_dismiss() {
    let mut ring = locked(Ring::gnome());
    ring.prompting = Prompting::Waiting;
    let (_bus, keyring, keeper) = served(ring);
    let driver = driver(keeper);
    let waiting = unlock(&driver);
    keyring.wait_until("the window shows", |ring| ring.shown.len() == 1);
    driver.cancel(&waiting);
    keyring.wait_until("it is dismissed", |ring| ring.dismissed == 1);
    let closing = unlock_when_free(&driver);
    keyring.wait_until("another window shows", |ring| ring.shown.len() == 2);
    driver.close();
    keyring.wait_until("the close dismisses it", |ring| ring.dismissed == 2);
    drop(closing);
}

/// An `unlock` that is not `Busy` behind one that was just cancelled.
fn unlock_when_free(
    driver: &framebind_test::plugin::half::HalfDriver,
) -> framebind_test::plugin::half::CallTicket {
    let begun = std::time::Instant::now();
    loop {
        let ticket = unlock(driver);
        driver.wait_for_calls();
        if ticket.try_answer().is_none() {
            return ticket;
        }
        assert!(begun.elapsed() < super::fixture::LONG, "it stays Busy");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_works_while_unlock_waits() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    ring.prompting = Prompting::Waiting;
    let (_bus, keyring, keeper) = served(ring);
    let link = Arc::clone(keeper.share.link());
    let driver = driver(keeper);
    let waiting = unlock(&driver);
    keyring.wait_until("the window shows", |ring| ring.shown.len() == 1);
    let beside = super::ServiceKeeper::over(super::app(APP), &link, PATIENT);
    assert_eq!(put(&beside, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.callers().len()), 1);
    driver.cancel(&waiting);
    keyring.wait_until("it is dismissed", |ring| ring.dismissed == 1);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_dies_during_a_prompt_is_unavailable() {
    let mut ring = locked(Ring::gnome());
    ring.prompting = Prompting::Leaving;
    let (_bus, _keyring, keeper) = served(ring);
    let unavailable = Err(code(ErrorCode::Unavailable));
    assert_eq!(unlock_answer(&unlock(&driver(keeper))), unavailable);

    // While the window waits, and not in the call that shows it.
    let mut ring = locked(Ring::gnome());
    ring.prompting = Prompting::Waiting;
    let (_bus, keyring, keeper) = served(ring);
    let driver = driver(keeper);
    let waiting = unlock(&driver);
    keyring.wait_until("the window shows", |ring| ring.shown.len() == 1);
    drop(keyring);
    assert_eq!(unlock_answer(&waiting), unavailable);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_programs_signal_ends_no_prompt() {
    let mut ring = locked(Ring::gnome());
    ring.prompting = Prompting::Waiting;
    let (bus, keyring, keeper) = served(ring);
    let driver = driver(keeper);
    let waiting = unlock(&driver);
    keyring.wait_until("the window shows", |ring| ring.shown.len() == 1);
    let (caller, prompt) = keyring.with(|ring| (ring.callers(), ring.shown[0].clone()));
    let peer = Peer::join(&bus);
    peer.run(peer.connection().emit_signal(
        Some(caller[0].as_str()),
        prompt,
        "org.freedesktop.Secret.Prompt",
        "Completed",
        &(false, Value::from("")),
    ));
    peer.wait_for_bus();
    // Were the signal taken, the `unlock` would go on and never send this.
    driver.cancel(&waiting);
    keyring.wait_until("it is dismissed", |ring| ring.dismissed == 1);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_late_yes_deletes_nothing_newer() {
    let mut ring = Ring::keepassxc();
    let old = ring.plant(0, APP, "token", b"old");
    ring.prompting = Prompting::Waiting;
    let (bus, keyring, keeper) = served_within(ring, SHORT_PROMPT);
    assert_eq!(keeper.delete("token"), Err(ErrorCode::Locked));
    keyring.with(|ring| {
        ring.prompting = Prompting::Accepted;
        ring.clock += 1;
    });
    let shown = keyring.with(|ring| ring.shown.len());
    for bytes in [b"new", b"two"] {
        assert_eq!(put(&keeper, "token", bytes), Ok(()));
        assert_eq!(get(&keeper, "token"), found(bytes));
    }
    let more = keyring.with(|ring| ring.shown.len()) - shown;
    assert_eq!(
        more, 1,
        "the new item's, and no second window for the old one"
    );
    keyring.with(|ring| ring.say_yes_late());
    assert_eq!(get(&keeper, "token"), found(b"two"));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b"two"]);
    // Another service's item of the same path is another item.
    let link = Arc::clone(keeper.share.link());
    assert!(link.has_window(&old));
    let kept = keyring.leave();
    let _next = FakeKeyring::serve(&bus.address, kept, &Bench::new());
    assert_eq!(get(&keeper, "token"), found(b"two"));
    assert!(!link.has_window(&old));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_item_without_a_secret_is_none() {
    let mut ring = Ring::keepassxc();
    ring.prompting = Prompting::LeavingAnEmptyItem;
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Refused));
    assert_eq!(keyring.with(|ring| ring.secrets()), [b""]);
    assert_eq!(get(&keeper, "token"), Ok(None));
    // The engine asks this behind a "none", and takes another answer for a lost one.
    assert_eq!(keeper.look("token"), Ok(Kept::Nothing));
    keyring.with(|ring| ring.prompting = Prompting::Accepted);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keeper.look("token"), Ok(Kept::Secret));
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
fn only_the_services_own_word_ends_a_prompt() {
    const OWNER: &str = ":1.7";
    const PATH: &str = "/prompt/1";
    const PROMPT: &str = "org.freedesktop.Secret.Prompt";
    let signal = |sender: &'static str, path: &'static str, interface: &'static str| {
        Message::signal(path, interface, "Completed")
            .and_then(|signal| signal.sender(sender)?.build(&(false, Value::from(""))))
            .expect("the signal builds")
    };
    let left = |sender: &'static str, name: &str, now: &str| {
        Message::signal("/org/freedesktop/DBus", BUS, "NameOwnerChanged")
            .and_then(|signal| signal.sender(sender)?.build(&(name, OWNER, now)))
            .expect("the signal builds")
    };
    let ends = |message: &Message| {
        let path = OwnedObjectPath::try_from(PATH).expect("a path");
        let mut watched = Watched::new(OWNER, &path);
        watched.see(message);
        watched.take_end()
    };
    assert_eq!(ends(&signal(OWNER, PATH, PROMPT)), Some(Ok(None)));
    assert_eq!(ends(&signal(":1.8", PATH, PROMPT)), None, "another program");
    assert_eq!(ends(&signal(OWNER, "/prompt/2", PROMPT)), None);
    assert_eq!(ends(&signal(OWNER, PATH, "org.example.Prompt")), None);
    let gone = Some(Err(Failure::Unavailable));
    assert_eq!(ends(&left(BUS, OWNER, "")), gone);
    assert_eq!(ends(&left(":1.8", OWNER, "")), None, "not the bus");
    assert_eq!(ends(&left(BUS, ":1.8", "")), None, "another one left");
    assert_eq!(ends(&left(BUS, OWNER, ":1.9")), None);
}

/// Runs an `unlock` over `ring` whose cancel comes behind the call that `stop_at` names.
fn unlock_stopped(mut ring: Ring, stop_at: Option<&'static str>) -> (FakeKeyring, TestBus) {
    let stop = Arc::new(Stop::default());
    match stop_at {
        Some(method) => {
            let fired = Arc::clone(&stop);
            ring.behind(method, move |_| fired.fire());
        }
        None => stop.fire(),
    }
    let (bus, keyring, keeper) = served(ring);
    let unlocked = bounded(async {
        let mut keyring = Keyring::open(keeper.share.link(), APP, PATIENT).await?;
        keyring.unlock(&stop).await
    });
    assert_eq!(unlocked, Err(Failure::Cancelled), "{stop_at:?}");
    (keyring, bus)
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_cancel_shows_no_further_window() {
    let two_locked = || {
        let mut ring = Ring::keepassxc();
        ring.add_collection("second", true);
        ring.collections[0].is_locked = true;
        ring
    };
    let count = |keyring: &FakeKeyring, method| keyring.with(|ring| ring.count(method));
    let (keyring, _bus) = unlock_stopped(two_locked(), None);
    assert_eq!(count(&keyring, "Unlock"), 0, "cancelled before the first");
    let (keyring, _bus) = unlock_stopped(two_locked(), Some("Unlock"));
    assert_eq!(count(&keyring, "Prompt"), 0, "right before its window");
    assert_eq!(count(&keyring, "Dismiss"), 1);
    let (keyring, _bus) = unlock_stopped(two_locked(), Some("Prompt"));
    assert_eq!(count(&keyring, "Unlock"), 1, "between two windows");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_prompt_with_no_answer_is_dismissed() {
    let mut ring = Ring::keepassxc();
    ring.wrong.insert("Prompt", Wrong::Silence);
    let bounds = Bounds {
        step_ms: SHORT_MS,
        ..PATIENT
    };
    let (_bus, keyring, keeper) = served_within(ring, bounds);
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::TimedOut));
    assert_eq!(keyring.with(|ring| ring.dismissed), 1);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_window_is_not_shown_again_by_itself() {
    // The service leaves in the window of a new item, and another one is there at once.
    let mut ring = Ring::keepassxc();
    ring.prompting = Prompting::Leaving;
    let (bus, first, keeper) = served(ring);
    let next = Arc::new(Mutex::new(None));
    let serve_next = |ring: &mut Ring, method, state: Ring| {
        let (address, next) = (bus.address.clone(), Arc::clone(&next));
        ring.ahead_of(method, move |_| {
            let other = FakeKeyring::serve(&address, state, &Bench::new());
            *lock(&next) = Some(other);
        });
    };
    first.with(|ring| serve_next(ring, "Prompt", Ring::keepassxc()));
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Unavailable));
    let second = lock(&next).take().expect("it took the name");
    assert_eq!(second.with(|ring| ring.count("CreateItem")), 0);
    drop((first, second));

    // The same between two steps of an `unlock`, after its first window.
    let first = FakeKeyring::serve(&bus.address, locked(Ring::gnome()), &Bench::new());
    first.with(|ring| {
        serve_next(ring, "ReadAlias", locked(Ring::gnome()));
        ring.wrong.insert("ReadAlias", Wrong::Silence);
    });
    let driver = driver(keeper);
    let unlocking = unlock(&driver);
    first.wait_until("the step came", |ring| ring.count("ReadAlias") == 1);
    drop(first);
    let answer = unlock_answer(&unlocking);
    assert_eq!(answer, Err(code(ErrorCode::Unavailable)));
    let second = lock(&next).take().expect("it took the name");
    assert!(second.with(|ring| ring.shown.is_empty()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_rule_that_stays_ends_the_connection() {
    let mut ring = locked(Ring::gnome());
    ring.prompting = Prompting::Waiting;
    let bounds = Bounds {
        step_ms: 1_000,
        ..PATIENT
    };
    let (bus, keyring, keeper) = served_within(ring, bounds);
    let link = Arc::clone(keeper.share.link());
    let driver = driver(keeper);
    let waiting = unlock(&driver);
    keyring.wait_until("the window shows", |ring| ring.shown.len() == 1);
    // The bus takes the messages and answers none, so nobody knows whether the rules are gone.
    bus.freeze();
    driver.cancel(&waiting);
    let begun = Instant::now();
    while link.held().is_some() {
        assert!(begun.elapsed() < LONG, "the connection is kept");
        std::thread::yield_now();
    }
}
