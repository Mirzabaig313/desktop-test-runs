//! A service that lies, says nothing, or is another program.

use std::sync::{Arc, Mutex};

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{ErrorCode, SecretKeeper};
use zbus::message::Message;

use super::fake::{FakeKeyring, Ring, Wrong};
use super::fixture::{Peer, lock};
use super::{ANY, APP, Bounds, PATIENT, SHORT_MS, found, get, put, served, served_within};
use crate::service::line::{BUS, is_answer};
use crate::service_rules::MAX_SEARCH_MATCHES;

const CORRUPT: ErrorCode = ErrorCode::Corrupt;
const UNAVAILABLE: ErrorCode = ErrorCode::Unavailable;

fn with_a_token() -> Ring {
    let mut ring = Ring::gnome();
    ring.plant(0, APP, "token", b"kept");
    ring
}

#[test]
fn a_reply_from_another_sender_is_dropped() {
    let call = Message::method_call("/a", "Method")
        .sender(":1.7")
        .build(&())
        .expect("the call builds");
    let serial = call.primary_header().serial_num();
    let answer = |sender: &'static str| {
        Message::method_return(&call.header())
            .sender(sender)
            .build(&())
            .expect("the answer builds")
    };
    assert!(is_answer(&answer(":1.8"), serial, ":1.8"));
    assert!(!is_answer(&answer(":1.9"), serial, ":1.8"));
    assert!(!is_answer(&call, serial, ":1.7"), "a call is no answer");
    let error = |sender: &'static str| {
        Message::error(&call.header(), "org.freedesktop.DBus.Error.NoReply")
            .sender(sender)
            .build(&())
            .expect("the error builds")
    };
    assert!(is_answer(&error(BUS), serial, ":1.8"), "it left");
    assert!(!is_answer(&error(":1.9"), serial, ":1.8"));
    assert!(!is_answer(&answer(BUS), serial, ":1.8"), "no error");
    let other = serial.checked_add(1).expect("a small number");
    assert!(!is_answer(&answer(":1.8"), other, ":1.8"));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_changed_owner_gets_no_secret() {
    let (bus, first, keeper) = served(Ring::gnome());
    let second = Arc::new(Mutex::new(None));
    let (address, taken) = (bus.address.clone(), Arc::clone(&second));
    // Another program takes the name once the put has found its way to the first one.
    first.with(|ring| {
        ring.behind("SearchItems", move |_| {
            let other = FakeKeyring::serve(&address, Ring::gnome(), &Bench::new());
            *lock(&taken) = Some(other);
        });
    });
    assert_eq!(put(&keeper, "token", b"ours"), Ok(()));
    let second = lock(&second).take().expect("it took the name");
    assert_eq!(second.with(|ring| ring.calls.len()), 0);
    assert_eq!(first.with(|ring| ring.secrets()), [b"ours"]);
    // The next call is to the program that has the name then.
    assert_eq!(get(&keeper, "token"), Ok(None));
    assert_eq!(second.with(|ring| ring.count("OpenSession")), 1);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_reply_of_a_wrong_type_is_corrupt() {
    // What is said of an item of the app's is damaged; what is said of the service is no store.
    let answers = [
        ("SearchItems", CORRUPT),
        ("GetSecret", CORRUPT),
        ("Modified", CORRUPT),
        ("OpenSession", UNAVAILABLE),
        ("Collections", UNAVAILABLE),
        ("Locked", UNAVAILABLE),
    ];
    for (method, expected) in answers {
        let mut ring = with_a_token();
        ring.plant(0, APP, "token", b"kept");
        ring.wrong.insert(method, Wrong::Type);
        let (_bus, keyring, keeper) = served(ring);
        assert_eq!(get(&keeper, "token"), Err(expected), "{method}");
        assert_eq!(keyring.with(|ring| ring.items().count()), 2);
    }
    for method in ["ReadAlias", "CreateItem"] {
        let mut ring = Ring::gnome();
        ring.wrong.insert(method, Wrong::Type);
        let (_bus, _keyring, keeper) = served(ring);
        assert_eq!(put(&keeper, "token", b"new"), Err(UNAVAILABLE), "{method}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_empty_value_is_corrupt() {
    let mut ring = Ring::kwallet();
    ring.plant(0, APP, "token", b"");
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(CORRUPT));
    // KWallet has no bytes either for an item whose wallet closed behind the search.
    keyring.with(|ring| {
        let path = ring.items().next().expect("planted").path.clone();
        ring.change(&path, |item| item.secret = b"kept".to_vec());
        ring.behind("SearchItems", |ring| ring.lock_all(true));
    });
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::Locked));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_secret_past_the_cap_is_refused() {
    for len in [MAX_SECRET_BYTES + 1, 2 << 20] {
        let mut ring = Ring::gnome();
        ring.plant(0, APP, "token", &vec![7; len]);
        let (_bus, _keyring, keeper) = served(ring);
        assert_eq!(get(&keeper, "token"), Err(CORRUPT), "{len} bytes");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_secret_of_another_session_is_corrupt() {
    for wrong in [Wrong::OtherSession, Wrong::Parameters] {
        let mut ring = with_a_token();
        ring.wrong.insert("Secret", wrong);
        let (_bus, _keyring, keeper) = served(ring);
        assert_eq!(get(&keeper, "token"), Err(CORRUPT));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_search_past_its_cap_is_corrupt() {
    let (_bus, keyring, keeper) = served(Ring::gnome());
    let matches =
        |count| keyring.with(|ring| ring.wrong.insert("SearchItems", Wrong::Matches(count)));
    matches(MAX_SEARCH_MATCHES);
    assert!(keeper.look("token").is_ok());
    matches(MAX_SEARCH_MATCHES + 1);
    assert_eq!(keeper.look("token"), Err(CORRUPT));
    assert_eq!(keeper.delete("token"), Err(CORRUPT));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_answer_past_its_cap_is_not_read() {
    for (len, expected) in [(1_000, Ok(())), (2 << 20, Err(UNAVAILABLE))] {
        let mut ring = Ring::gnome();
        ring.wrong.insert("CreateItem", Wrong::LongPath(len));
        let (_bus, _keyring, keeper) = served(ring);
        assert_eq!(put(&keeper, "token", b"new"), expected, "{len} bytes");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn too_many_collections_are_unavailable() {
    let mut ring = Ring::gnome();
    for number in 0..256 {
        ring.add_collection(&format!("c{number}"), false);
    }
    let (_bus, keyring, keeper) = served(ring);
    assert_eq!(get(&keeper, "token"), Err(UNAVAILABLE));
    assert_eq!(keyring.with(|ring| ring.count("Get")), 1);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_service_that_never_answers_times_out() {
    const SHORT: Bounds = Bounds {
        step_ms: SHORT_MS,
        ..PATIENT
    };
    let mut ring = with_a_token();
    ring.plant(0, APP, "another", b"other");
    ring.wrong.insert("GetSecret", Wrong::Silence);
    ring.wrong.insert("SetSecret", Wrong::Silence);
    let (bus, keyring, keeper) = served_within(ring, SHORT);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::TimedOut));
    assert!(
        keeper.share.link().held().is_none(),
        "the late answer holds a secret"
    );
    let callers = keyring.with(|ring| ring.callers());
    assert_eq!(Peer::join(&bus).count_left(&callers), 0, "it is closed");
    assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::TimedOut));
    assert!(keeper.share.link().held().is_some(), "one step ended");
    // The late answers are not taken for those of the next call.
    keyring.answer_late();
    assert_eq!(get(&keeper, "another"), found(b"other"));
    assert_eq!(get(&keeper, "token"), found(b"new"), "it stored late");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_call_ends_at_its_own_bound() {
    let mut ring = with_a_token();
    ring.wrong.insert("GetSecret", Wrong::Silence);
    let bounds = Bounds {
        call_ms: SHORT_MS,
        ..PATIENT
    };
    let (_bus, _keyring, keeper) = served_within(ring, bounds);
    assert_eq!(get(&keeper, "token"), Err(ErrorCode::TimedOut));
    assert!(keeper.share.link().held().is_none(), "it was cut off");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn each_error_of_the_service_has_its_answer() {
    let answers = [
        ("org.freedesktop.Secret.Error.IsLocked", ErrorCode::Locked),
        ("org.freedesktop.Secret.Error.NoSuchObject", UNAVAILABLE),
        ("org.freedesktop.DBus.Error.AccessDenied", UNAVAILABLE),
        ("org.freedesktop.DBus.Error.Failed", UNAVAILABLE),
    ];
    for (name, expected) in answers {
        let mut ring = with_a_token();
        ring.wrong.insert("GetSecret", Wrong::Error(name));
        ring.wrong.insert(
            "SetSecret",
            Wrong::Error("org.freedesktop.Secret.Error.IsLocked"),
        );
        let (_bus, keyring, keeper) = served(ring);
        assert_eq!(keeper.get("token", ANY).err(), Some(expected), "{name}");
        assert_eq!(put(&keeper, "token", b"new"), Err(ErrorCode::Locked));
        assert_eq!(keyring.with(|ring| ring.secrets()), [b"kept"]);
    }
}
