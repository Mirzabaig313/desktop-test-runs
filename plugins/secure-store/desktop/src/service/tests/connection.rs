//! The connection: with no store, how long there is one, what is done when it is lost, and that
//! nothing waits on it at rest.

use std::process::Command;
use std::sync::{Arc, Mutex, Weak};

use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{
    ErrorCode, Hardware, KeyHolder, PUT, Readers, SecretKeeper,
};
use framebind_portal::Bus;
use framebind_test::free_spy::watch;
use framebind_test::plugin::half::HalfDriver;
use futures_lite::{StreamExt, future};
use zbus::MessageStream;
use zbus::message::{Message, Type};

use super::fake::{FakeKeyring, Ring, Wrong};
use super::fixture::{
    LONG, Peer, SilentBus, TestBus, TestFolder, addresses_of_no_bus, bounded, is_alone,
    is_thread_of_zbus, open_sockets, thread_names,
};
use super::{
    ANY, APP, Bounds, PATIENT, SHORT_MS, ServiceKeeper, app, code, driver, found, get, keeper,
    link, put, served, unlock, unlock_answer,
};
use crate::SecureStoreHalf;
use crate::service::line::{Failure, Line};
use crate::service::link::{Link, SERVICE_NAME};
use crate::service_rules::MAX_SEARCH_MATCHES;

const UNAVAILABLE: ErrorCode = ErrorCode::Unavailable;

/// Every call of a keeper with no store is `Unavailable`.
fn assert_no_store(keeper: &ServiceKeeper) {
    assert_eq!(get(keeper, "token"), Err(UNAVAILABLE));
    assert_eq!(put(keeper, "token", b"new"), Err(UNAVAILABLE));
    assert_eq!(keeper.delete("token"), Err(UNAVAILABLE));
    assert_eq!(keeper.clear(), Err(UNAVAILABLE));
    assert_eq!(keeper.look("token"), Err(UNAVAILABLE));
    assert_eq!(keeper.count(), Err(UNAVAILABLE));
    assert_eq!(keeper.security(ANY), Err(UNAVAILABLE));
}

#[test]
fn no_bus_is_unavailable() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        let link = Arc::new(Link::new(Bus::At(address)));
        let keeper = ServiceKeeper::over(app(APP), &link, PATIENT);
        assert_no_store(&keeper);
        let unlocked = unlock_answer(&unlock(&driver(keeper)));
        assert_eq!(unlocked, Err(code(UNAVAILABLE)));
    }
    assert!(!folder.0.join("made").exists(), "no program runs");
}

#[test]
fn a_bus_that_never_answers_times_out() {
    let bus = SilentBus::new();
    let link = Arc::new(Link::new(Bus::At(bus.address.clone())));
    let bounds = Bounds {
        step_ms: SHORT_MS,
        ..PATIENT
    };
    let keeper = ServiceKeeper::over(app(APP), &link, bounds);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::TimedOut));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_service_is_unavailable() {
    let bus = TestBus::start();
    assert_no_store(&keeper(&bus));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_does_not_run_is_started() {
    let bus = TestBus::that_starts_for(SERVICE_NAME, |folder| {
        format!(
            "/bin/sh -c \"touch {}/started; sleep 20\"",
            folder.display()
        )
    });
    let keeper = keeper(&bus);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| get(&keeper, "token"));
        let begun = std::time::Instant::now();
        while !bus.folder.0.join("started").exists() {
            assert!(begun.elapsed() < LONG, "the bus starts no program");
            std::thread::yield_now();
        }
        let _keyring = FakeKeyring::serve(&bus.address, Ring::gnome(), &Bench::new());
        assert_eq!(read.join().expect("no panic"), Ok(None));
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_plain_transfer_is_unavailable() {
    let mut ring = Ring::gnome();
    ring.takes_plain = false;
    let (_bus, keyring, keeper) = served(ring);
    assert_no_store(&keeper);
    let is_asked_alone = |(name, _): &(String, String)| name == "OpenSession";
    assert!(keyring.with(|ring| ring.calls.iter().all(is_asked_alone)));
}

/// What the connection that is kept still holds of a secret, by what is freed as it ends. A call that
/// timed out ends it (`hostile::a_service_that_never_answers_times_out`), and the one call that can
/// be cancelled, `unlock`, carries no secret.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_at_rest_holds_no_secret() {
    const READ: &str = "a secret that was read";
    const WRITTEN: &str = "a secret that was written";
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", READ.as_bytes());
    let (_bus, _keyring, keeper) = served(ring);
    let ends_clean = |marker| {
        let link = keeper.share.link();
        assert!(link.held().is_some(), "one is kept");
        let ((), freed) = watch(marker, || link.forget());
        assert_eq!(freed, 0, "{marker}");
    };
    drop(keeper.get("token", ANY).expect("it is there"));
    ends_clean(READ);
    assert_eq!(put(&keeper, "other", WRITTEN.as_bytes()), Ok(()));
    ends_clean(WRITTEN);
}

/// Set in the process that has an empty home folder.
const HOMELESS: &str = "FRAMEBIND_SECURE_STORE_TEST_HOME";

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn nothing_is_written_to_disk_without_a_service() {
    if std::env::var_os(HOMELESS).is_some() {
        let half = SecureStoreHalf::new("org.example.App").expect("the id is good");
        let driver = HalfDriver::new(Arc::new(half));
        // A put of "token" with the secret "abc", as it comes over the wire.
        let put = b"\x01\x00\x05\0\0\0token\x03\0\0\0abc".to_vec();
        let answer = driver.call(PUT, put).answer();
        assert_eq!(answer, Err(UNAVAILABLE.into()));
        return;
    }
    let bus = TestBus::start();
    let home = TestFolder::new("home");
    let test = "service::tests::connection::nothing_is_written_to_disk_without_a_service";
    let output = Command::new("timeout")
        .args(["--kill-after=5", "60"])
        .arg(std::env::current_exe().expect("this test's program"))
        .args(["--exact", "--include-ignored", test])
        .env(HOMELESS, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address.to_string())
        .envs(
            [
                "HOME",
                "XDG_DATA_HOME",
                "XDG_CONFIG_HOME",
                "XDG_STATE_HOME",
                "XDG_CACHE_HOME",
                "XDG_RUNTIME_DIR",
                "TMPDIR",
            ]
            .map(|name| (name, &home.0)),
        )
        .current_dir(&home.0)
        .output()
        .expect("the test runs again");
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{shown}");
    assert!(shown.contains("1 passed"), "the test ran: {shown}");
    let left = std::fs::read_dir(&home.0).expect("the folder is there");
    assert_eq!(left.count(), 0, "the home folder is still empty");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn calls_share_one_connection() {
    let mut ring = Ring::gnome();
    ring.add_collection("second", true);
    let (bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"new"));
    let driver = driver(keeper);
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
    let callers = keyring.with(|ring| {
        assert_eq!(ring.count("OpenSession"), 1);
        ring.callers()
    });
    assert_eq!(callers.len(), 1);
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(
        Peer::join(&bus).count_left(&callers),
        0,
        "the close ends it"
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn two_halves_share_one_connection() {
    static PLACE: Mutex<Weak<Link>> = Mutex::new(Weak::new());
    let bus = TestBus::start();
    let keyring = FakeKeyring::serve(&bus.address, Ring::gnome(), &Bench::new());
    let half = || ServiceKeeper::over(app(APP), &Link::shared(&PLACE, bus.bus()), PATIENT);
    let (first, second) = (half(), half());
    assert_eq!(put(&first, "token", b"new"), Ok(()));
    assert_eq!(get(&second, "token"), found(b"new"));
    let callers = keyring.with(|ring| ring.callers());
    assert_eq!(callers.len(), 1);
    first.on_close()();
    first.on_close()();
    assert_eq!(get(&second, "token"), found(b"new"));
    assert_eq!(keyring.with(|ring| ring.callers()), callers);
    drop(second);
    let peer = Peer::join(&bus);
    assert_eq!(peer.count_left(&callers), 0, "the last close ends it");
    // A call that goes on behind the close leaves none either.
    assert_eq!(get(&first, "token"), found(b"new"));
    let callers = keyring.with(|ring| ring.callers());
    assert_eq!(callers.len(), 2);
    assert_eq!(peer.count_left(&callers), 0);
    drop(first);
    assert_eq!(get(&half(), "token"), found(b"new"));
}

#[test]
fn the_halves_of_a_process_have_one_link() {
    let (first, second) = (Link::of_the_process(), Link::of_the_process());
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn two_first_calls_share_one_connection() {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"kept");
    ring.wrong.insert("OpenSession", Wrong::Silence);
    let (_bus, keyring, first) = served(ring);
    let second = ServiceKeeper::over(app(APP), first.share.link(), PATIENT);
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| get(&first, "token"));
        keyring.wait_until("the first one opens", |ring| ring.count("OpenSession") == 1);
        keyring.with(|ring| ring.wrong.clear());
        assert_eq!(get(&second, "token"), found(b"kept"));
        keyring.answer_late();
        assert_eq!(slow.join().expect("no panic"), found(b"kept"));
    });
    let mut readers = keyring.with(|ring| {
        let reads = ring.calls.iter().filter(|(name, _)| name == "GetSecret");
        reads.map(|(_, caller)| caller.clone()).collect::<Vec<_>>()
    });
    assert_eq!(readers.len(), 2);
    readers.dedup();
    assert_eq!(readers.len(), 1, "the slow one took the other's");
}

/// Ends the connection that `keeper` holds, as the bus does when it drops one.
fn lose_connection(keeper: &ServiceKeeper) {
    let held = keeper.share.link().held().expect("one is held");
    bounded(zbus::Connection::clone(&held.connection).close()).expect("the socket closes");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_lost_connection_is_made_again() {
    let (_bus, keyring, keeper) = served(Ring::gnome());
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    lose_connection(&keeper);
    assert_eq!(get(&keeper, "token"), found(b"new"));
    lose_connection(&keeper);
    assert_eq!(put(&keeper, "token", b"newer"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.callers().len()), 3);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_lost_in_a_call_is_made_again() {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"kept");
    ring.wrong.insert("GetSecret", Wrong::Silence);
    let (_bus, keyring, keeper) = served(ring);
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&keeper, "token"));
        keyring.wait_until("the call came", |ring| ring.count("GetSecret") == 1);
        keyring.with(|ring| ring.wrong.clear());
        lose_connection(&keeper);
        assert_eq!(call.join().expect("no panic"), found(b"kept"));
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_session_that_was_forgotten_is_opened_again() {
    let (_bus, keyring, keeper) = served(Ring::gnome());
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    keyring.with(|ring| ring.forget_sessions());
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_unlock_of_the_old_connection_is_gone() {
    let mut ring = Ring::keepassxc();
    ring.grants_each = true;
    ring.plant(0, APP, "token", b"kept");
    let (_bus, _keyring, first) = served(ring);
    let link = Arc::clone(first.share.link());
    let keeper = ServiceKeeper::over(app(APP), &link, PATIENT);
    let driver = driver(first);
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"kept"));
    lose_connection(&keeper);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::Locked));
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
    assert_eq!(get(&keeper, "token"), found(b"kept"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_came_back_is_asked_again() {
    let mut ring = Ring::keepassxc();
    ring.grants_each = true;
    let (bus, keyring, keeper) = served(ring);
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    let kept = keyring.leave();
    assert_eq!(get(&keeper, "token"), Err(UNAVAILABLE), "never none");
    let keyring = FakeKeyring::serve(&bus.address, kept, &Bench::new());
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::Locked));
    let is_kept = keyring.with(|ring| {
        ring.grants_each = false;
        ring.count("OpenSession") == 1
    });
    assert!(is_kept, "a session with the new one");
    assert_eq!(get(&keeper, "token"), found(b"new"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_lost_in_a_call_is_asked_again() {
    // Another service answers the second try. The first one leaves at the call that is named.
    for (method, is_kept) in [("GetSecret", true), ("SetSecret", true), ("Delete", false)] {
        let mut ring = Ring::gnome();
        ring.plant(0, APP, "token", b"kept");
        let (bus, first, keeper) = served(ring);
        first.with(|ring| ring.wrong.insert(method, Wrong::Silence));
        std::thread::scope(|scope| {
            let call = scope.spawn(|| match method {
                "GetSecret" => assert_eq!(get(&keeper, "token"), found(b"kept")),
                "SetSecret" => assert_eq!(put(&keeper, "token", b"new"), Ok(())),
                _ => assert_eq!(keeper.delete("token"), Ok(true)),
            });
            first.wait_until("the call came", |ring| ring.count(method) == 1);
            // The next one has the name before the first one leaves, as after a restart by the bus.
            let mut next = Ring::gnome();
            if is_kept {
                next.plant(0, APP, "token", b"kept");
            }
            let _next = FakeKeyring::serve(&bus.address, next, &Bench::new());
            drop(first);
            call.join().expect("the call is right");
        });
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_put_lost_half_way_promises_nothing() {
    for (method, plants) in [("CreateItem", false), ("SetSecret", true)] {
        let mut ring = Ring::gnome();
        if plants {
            ring.plant(0, APP, "token", b"old");
        }
        ring.wrong.insert(method, Wrong::Silence);
        let (bus, first, keeper) = served(ring);
        std::thread::scope(|scope| {
            let call = scope.spawn(|| put(&keeper, "token", b"new"));
            first.wait_until("the call came", |ring| ring.count(method) == 1);
            let mut next = Ring::gnome();
            next.lock_all(true);
            let _next = FakeKeyring::serve(&bus.address, next, &Bench::new());
            drop(first);
            // `Locked` would say that the old secret is still there.
            assert_eq!(call.join().expect("no panic"), Err(UNAVAILABLE), "{method}");
        });
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn nothing_waits_on_the_connection_at_rest() {
    let mut ring = Ring::keepassxc();
    ring.lock_all(true);
    let (bus, keyring, first) = served(ring);
    let link = Arc::clone(first.share.link());
    let keeper = ServiceKeeper::over(app(APP), &link, PATIENT);
    let driver = driver(first);
    assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    assert_eq!(keyring.with(|ring| ring.shown.len()), 2);
    // The signals that the prompts were waited for with, once more. A rule left on the bus would
    // bring them here.
    keyring.tell_everybody();
    let owner = keyring.name();
    drop(keyring.leave());
    Peer::join(&bus).wait_for_bus();
    let held = link.held().expect("one is held");
    let mut messages = MessageStream::from(&held.connection);
    let mut line = Line::on(&link, held.connection.clone(), PATIENT.step_ms);
    assert!(bounded(line.ask_bus("NameHasOwner", &owner)).is_ok());
    drop(line);
    let mut signals = 0;
    while let Some(Some(Ok(message))) = bounded(future::poll_once(messages.next())) {
        signals += usize::from(message.message_type() == Type::Signal);
    }
    assert_eq!(signals, 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_flood_at_rest_loses_nothing() {
    let (bus, keyring, keeper) = served(Ring::gnome());
    assert_eq!(put(&keeper, "token", b"new"), Ok(()));
    let callers = keyring.with(|ring| ring.callers());
    let peer = Peer::join(&bus);
    let body = ("x".repeat(1_000),);
    let own = peer.connection();
    for _ in 0..5_000 {
        let sent = own.emit_signal(Some(callers[0].as_str()), "/a", "a.b", "Signal", &body);
        bounded(sent).expect("the bus takes it");
    }
    peer.wait_for_bus();
    assert_eq!(get(&keeper, "token"), found(b"new"));
    assert_eq!(keyring.with(|ring| ring.callers()), callers, "the same one");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_ended_half_leaves_nothing_open() {
    if !is_alone("service::tests::connection::an_ended_half_leaves_nothing_open") {
        return;
    }
    let bus = TestBus::start();
    let mut ring = Ring::keepassxc();
    ring.lock_all(true);
    let keyring = FakeKeyring::serve(&bus.address, ring, &Bench::new());
    let sockets = open_sockets();
    for _ in 0..3 {
        let link = link(&bus);
        let driver = driver(ServiceKeeper::over(app(APP), &link, PATIENT));
        assert_eq!(unlock_answer(&unlock(&driver)), Ok(()));
        let keeper = ServiceKeeper::over(app(APP), &link, PATIENT);
        assert_eq!(put(&keeper, "token", b"new"), Ok(()));
        drop(keeper);
        driver.close();
        driver.wait_for_hooks();
        assert_eq!(open_sockets(), sockets, "the close has closed it");
        keyring.with(|ring| ring.lock_all(true));
    }
    for name in thread_names() {
        assert!(!is_thread_of_zbus(&name), "a thread of zbus's: {name}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn security_says_any_program_can_read() {
    let mut ring = Ring::gnome();
    ring.lock_all(true);
    let (_bus, _keyring, keeper) = served(ring);
    assert_eq!(keeper.readers(), Readers::AnyProgramOfTheUser);
    assert_eq!(keeper.security(ANY), Ok(KeyHolder::Unknown));
}

#[test]
fn in_hardware_is_no_hardware() {
    let folder = TestFolder::new("no-bus");
    let nothing = addresses_of_no_bus(&folder).swap_remove(0);
    let link = Arc::new(Link::new(Bus::At(nothing)));
    let keeper = ServiceKeeper::over(app(APP), &link, PATIENT);
    assert_eq!(keeper.has_hardware(), Ok(Hardware::CertainlyNone));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_never_comes_up_is_unavailable() {
    let bus = TestBus::that_starts_for(SERVICE_NAME, |_| "/bin/sleep 20".to_owned());
    let bounds = Bounds {
        step_ms: SHORT_MS,
        ..PATIENT
    };
    let keeper = ServiceKeeper::over(app(APP), &link(&bus), bounds);
    assert_eq!(get(&keeper, "token"), Err(UNAVAILABLE));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_sent_in_part_ends_the_connection() {
    let (bus, _keyring, keeper) = served(Ring::gnome());
    assert_eq!(get(&keeper, "token"), Ok(None));
    let link = Arc::clone(keeper.share.link());
    let held = link.held().expect("one is held");
    // The bus reads nothing, so the socket takes the start of the message alone.
    bus.freeze();
    let request = Message::method_call("/a", "Method")
        .destination(held.owner.as_str())
        .build(&("x".repeat(8 << 20),));
    let mut line = Line::on(&link, held.connection.clone(), SHORT_MS);
    let answer = bounded(line.ask(&held.owner, request));
    assert_eq!(answer.err(), Some(Failure::TimedOut));
    assert!(link.held().is_none(), "nothing may follow it");
}

#[test]
fn what_is_noted_of_an_item_is_bounded() {
    let link = Link::new(Bus::Session);
    for number in 0..=MAX_SEARCH_MATCHES {
        link.note_window(&format!("/{number}"));
        link.note_hollow(&format!("/{number}"), true);
    }
    assert!(
        !link.has_window("/0") && !link.is_hollow("/0"),
        "the oldest"
    );
    assert!(link.has_window("/1") && link.is_hollow("/1"));
    link.note_hollow("/1", false);
    assert!(!link.is_hollow("/1"));
}
