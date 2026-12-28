//! The half over a portal the test serves on a private bus, over a bus that never answers, and
//! over none.
//!
//! The tests that need `dbus-daemon` (and `setpriv`, which ties it to the test) are ignored by
//! default. Run all on Linux with
//! `cargo test -p framebind-plugin-file-picker-desktop --lib -- --include-ignored`.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::{PluginError, Reader, Writer};
use framebind_plugin_file_picker::platform::{ErrorCode, PICK};
use framebind_portal::{Bus, PORTAL_PATH, block_on, connect, drive, end_connection};
use framebind_test::plugin::half::HalfDriver;
use futures_lite::{FutureExt, StreamExt, future, stream};
use zbus::Address;
use zbus::names::UniqueName;
use zbus::{OwnedObjectPath, Variant};

use super::{
    Failure, MAX_DIALOG_CALL_MS, MAX_OPEN_CALL_MS, PortalSource, REQUEST, Signals, object, run,
    wait_until_left,
};
use crate::half::FilePickerHalf;

mod fake;
mod file;
/// The private bus and what else the portal's tests share: `framebind-portal`'s own fixture.
#[path = "../../../../../../crates/framebind-portal/tests/fixture/mod.rs"]
mod fixture;

use fake::{FakePortal, Opening, Results, claim_the_portal, respond_as, uris};
use fixture::{
    LONG, Peer, SilentBus, TestBus, TestFolder, addresses_of_no_bus, is_alone, is_thread_of_zbus,
    open_sockets, thread_names, wait_closed,
};

const BOUND: Duration = Duration::from_millis(MAX_DIALOG_CALL_MS as u64);

/// A pick that offers any file.
const ANY_FILE: [u8; 5] = [1, 0, 0, 0, 0];

fn unreadable() -> Result<Vec<u8>, PluginError> {
    Err(ErrorCode::Unreadable.into())
}

/// The reply of a dialog the user closed.
fn closed() -> Result<Vec<u8>, PluginError> {
    Ok(vec![1, 0])
}

/// A picked file's reply, read field by field.
#[derive(Debug, PartialEq, Eq)]
struct Reply {
    name: String,
    mime_type: String,
    bytes: Vec<u8>,
}

/// The file of a reply; `None` for a closed dialog.
fn file_of(reply: &[u8]) -> Option<Reply> {
    let mut r = Reader::new(reply);
    assert_eq!(r.u8().ok(), Some(1), "the wire's version");
    if r.u8().expect("the result") == 0 {
        r.finish().expect("nothing after a closed dialog");
        return None;
    }
    let name = r.str().expect("the name").to_owned();
    let mime_type = r.str().expect("the type").to_owned();
    let size = r.u32().expect("the size");
    let bytes = r.bytes().expect("the bytes").to_vec();
    r.finish().expect("nothing after the bytes");
    assert_eq!(usize::try_from(size), Ok(bytes.len()));
    Some(Reply {
        name,
        mime_type,
        bytes,
    })
}

fn driver(address: &Address) -> HalfDriver {
    driver_bounded(address, MAX_OPEN_CALL_MS)
}

/// A half whose `OpenFile` has `open_bound_ms` in place of its long bound.
fn driver_bounded(address: &Address, open_bound_ms: u32) -> HalfDriver {
    let globs = PathBuf::from("/nowhere");
    let mut source = PortalSource::on(Bus::At(address.clone()), &globs);
    source.open_bound_ms = open_bound_ms;
    HalfDriver::new(Arc::new(FilePickerHalf::with_source(Some(source))))
}

/// A bus with a portal on it, and the half.
fn served(opening: Opening) -> (TestBus, FakePortal, HalfDriver) {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address, opening);
    let driver = driver(&bus.address);
    (bus, portal, driver)
}

fn pick(driver: &HalfDriver) -> framebind_test::plugin::half::CallTicket {
    driver.call(PICK, ANY_FILE.to_vec())
}

fn request(types: &[&str]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1);
    w.u32(u32::try_from(types.len()).expect("a few types"));
    for mime_type in types {
        w.str(mime_type);
    }
    w.finish()
}

#[test]
fn no_bus_is_missing() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        let answer = pick(&driver(&address)).answer();
        assert_eq!(answer, Err(PluginError::Missing), "{address}");
    }
    assert!(!folder.0.join("made").exists(), "no address's program runs");
}

#[test]
fn a_silent_bus_is_unreadable_in_time() {
    let bus = SilentBus::new();
    let begun = Instant::now();
    assert_eq!(pick(&driver(&bus.address)).answer(), unreadable());
    assert!(begun.elapsed() >= BOUND);
}

#[test]
fn a_cancel_leaves_a_silent_bus() {
    let bus = SilentBus::new();
    let driver = driver(&bus.address);
    let begun = Instant::now();
    let ticket = pick(&driver);
    let end = bus.wait_taken();
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert!(begun.elapsed() < BOUND, "it did not wait out the bound");
    wait_closed(end);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_picked_file_is_read() {
    let folder = TestFolder::new("picked");
    let path = folder.file("report 1.pdf", b"%PDF");
    let globs = folder.file("globs2", b"50:application/pdf:*.pdf\n");
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address, Opening::Handle);
    let source = PortalSource::on(Bus::At(bus.address.clone()), &globs);
    let driver = HalfDriver::new(Arc::new(FilePickerHalf::with_source(Some(source))));
    let ticket = pick(&driver);
    let call = portal.wait_open();
    let uri = format!("file://{}", path.display()).replace(' ', "%20");
    portal.respond(&call, 0, uris(&[&uri]));
    let reply = ticket.answer().expect("the file is read");
    let expected = Reply {
        name: "report 1.pdf".to_owned(),
        mime_type: "application/pdf".to_owned(),
        bytes: b"%PDF".to_vec(),
    };
    assert_eq!(file_of(&reply), Some(expected));
    driver.wait_for_calls();
    assert_eq!(portal.closes(), 0, "the dialog ended on its own");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_portal_is_asked_for_one_file() {
    let (_bus, portal, driver) = served(Opening::Handle);
    let mut paths = Vec::new();
    for (types, filters) in [
        (&[][..], None),
        (&["*/*"][..], None),
        (&["image/png", "*/*"][..], None),
        (
            &["application/pdf", "image/*"][..],
            Some(
                r#"[("application/pdf, image/*", [(uint32 1, "application/pdf"), (1, "image/*")])]"#,
            ),
        ),
    ] {
        let ticket = driver.call(PICK, request(types));
        let call = portal.wait_open();
        assert_eq!(
            (call.parent.as_str(), call.title.as_str()),
            ("", "Open File")
        );
        assert_eq!(call.options["modal"], "true");
        assert_eq!(call.options["multiple"], "false");
        assert_eq!(call.options.get("filters").map(String::as_str), filters);
        assert_eq!(call.options.len(), 3 + usize::from(filters.is_some()));
        portal.respond(&call, 1, Vec::new());
        assert_eq!(ticket.answer(), closed());
        paths.push(call.path);
    }
    let tokens: Vec<&str> = paths
        .iter()
        .map(|path| path.rsplit('/').next().expect("a token"))
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        assert_eq!(token.len(), "framebind_".len() + 32, "16 random bytes");
        assert!(!tokens[..index].contains(token), "a token of its own");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_dialog_that_ended_is_closed() {
    let (_bus, portal, driver) = served(Opening::Handle);
    for (response, answer) in [
        (1, closed()),
        // GTK's answer for the window's close button.
        (2, closed()),
        (3, unreadable()),
        (u32::MAX, unreadable()),
    ] {
        let ticket = pick(&driver);
        // A number other than 0 brings no file, whatever comes with it.
        portal.respond(&portal.wait_open(), response, uris(&["file:///etc/hosts"]));
        assert_eq!(ticket.answer(), answer, "response {response}");
    }
}

/// What a `Response` of a successful pick may not carry.
fn broken_results() -> Vec<Results> {
    let file = "file:///etc/hosts";
    vec![
        Vec::new(),
        uris(&[]),
        uris(&[file, file]),
        uris(&["https://example.com/a"]),
        uris(&["file://host/etc/hosts"]),
        uris(&["file:///etc/%00hosts"]),
        uris(&["file:///var/../etc/hosts"]),
        uris(&["file:///etc"]),
        vec![("uri", Variant::from(file))],
        vec![("uris", Variant::from(file))],
        vec![("uris", Variant::from(vec![1_u32]))],
        vec![("uris", Variant::from(vec![Variant::from(file)]))],
        vec![(
            "uris",
            Variant::Variant(Box::new(Variant::from(vec![file]))),
        )],
    ]
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn anything_but_one_local_file_is_unreadable() {
    let (_bus, portal, driver) = served(Opening::Handle);
    for (number, results) in broken_results().into_iter().enumerate() {
        let ticket = pick(&driver);
        portal.respond(&portal.wait_open(), 0, results);
        assert_eq!(ticket.answer(), unreadable(), "results {number}");
    }
    let ticket = pick(&driver);
    portal.respond_with_text(&portal.wait_open());
    assert_eq!(ticket.answer(), unreadable());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_file_chooser_is_missing() {
    let (bus, portal, driver) = served(Opening::Handle);
    for name in [
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
        "org.freedesktop.DBus.Error.UnknownObject",
        "org.freedesktop.DBus.Error.UnknownInterface",
        "org.freedesktop.DBus.Error.UnknownMethod",
        // The bus cannot start one.
        "org.freedesktop.DBus.Error.Spawn.ChildExited",
        "org.freedesktop.systemd1.UnitMasked",
    ] {
        portal.answer_openings(Opening::Error(name));
        assert_eq!(pick(&driver).answer(), Err(PluginError::Missing), "{name}");
    }
    portal.answer_openings(Opening::Error("org.freedesktop.portal.Error.NotAllowed"));
    assert_eq!(pick(&driver).answer(), unreadable());
    portal.answer_openings(Opening::Text);
    assert_eq!(pick(&driver).answer(), unreadable());
    drop(portal);
    assert_eq!(pick(&driver).answer(), Err(PluginError::Missing));
    drop(bus);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_silent_portal_is_unreadable_and_closed() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address, Opening::Held);
    let driver = driver_bounded(&bus.address, 300);
    let begun = Instant::now();
    let ticket = pick(&driver);
    let call = portal.wait_open();
    assert_eq!(ticket.answer(), unreadable());
    // The opening's own bound, not the one of the other steps.
    assert!((Duration::from_millis(300)..BOUND).contains(&begun.elapsed()));
    // Its dialog may still come, so it is closed.
    assert_eq!(portal.wait_close().path, call.path);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_cancel_shortens_the_wait_to_open() {
    let (_bus, portal, driver) = served(Opening::Held);
    let ticket = pick(&driver);
    let call = portal.wait_open();
    let begun = Instant::now();
    driver.cancel(&ticket);
    // Its guard is 10 s, and the bound of an opening alone 25 s.
    driver.wait_for_calls();
    assert!(begun.elapsed() >= BOUND);
    assert_eq!(portal.wait_close().path, call.path);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_requests_handle_is_refused() {
    const OTHER: &str = "/org/freedesktop/portal/desktop/request/1_1/other";
    let (_bus, portal, driver) = served(Opening::Other(OTHER));
    let ticket = pick(&driver);
    let call = portal.wait_open();
    assert_eq!(ticket.answer(), unreadable());
    let close = portal.wait_close();
    assert_eq!((close.path.as_str(), close.caller), (OTHER, call.caller));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_response_of_anothers_is_passed_over() {
    let (bus, portal, driver) = served(Opening::Handle);
    let folder = TestFolder::new("others");
    let uri = |name: &str| format!("file://{}", folder.file(name, b"x").display());
    let (planted, picked) = (uri("planted"), uri("picked"));
    let ticket = pick(&driver);
    let call = portal.wait_open();
    // Another program on the bus, at the request's own path.
    let peer = Peer::join(&bus);
    respond_as(&peer, &call.caller, &call.path, &planted);
    // The portal itself, of other requests.
    let sibling = format!("{}x", call.path);
    let below = format!("{}/1", call.path);
    for path in [sibling.as_str(), below.as_str(), PORTAL_PATH] {
        portal.respond_at(&call, path, 0, uris(&[&planted]));
    }
    portal.respond(&call, 0, uris(&[&picked]));
    // A second answer of the portal's changes nothing.
    portal.respond(&call, 0, uris(&[&planted]));
    let reply = ticket.answer().expect("the file is read");
    assert_eq!(
        file_of(&reply).map(|file| file.name),
        Some("picked".to_owned())
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_forged_owner_does_not_answer() {
    let (bus, portal, driver) = served(Opening::Handle);
    let folder = TestFolder::new("forged");
    let uri = |name: &str| format!("file://{}", folder.file(name, b"x").display());
    let ticket = pick(&driver);
    let call = portal.wait_open();
    // Another program says, as if it were the bus, that it is the portal now.
    let peer = Peer::join(&bus);
    claim_the_portal(&peer, &call.caller);
    respond_as(&peer, &call.caller, &call.path, &uri("planted"));
    portal.respond(&call, 0, uris(&[&uri("picked")]));
    let reply = ticket.answer().expect("the file is read");
    let name = file_of(&reply).map(|file| file.name);
    assert_eq!(name, Some("picked".to_owned()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_new_owner_does_not_answer() {
    let bus = TestBus::start();
    let first = FakePortal::serve(&bus.address, Opening::Handle);
    let connection = block_on(connect(&bus.bus())).expect("the bus takes the half");
    let caller = connection.unique_name().expect("the bus named it");
    let first_name = UniqueName::try_from(first.name()).expect("the bus gives a name");
    let path = format!("{PORTAL_PATH}/request/1_1/token");
    let wait = async {
        let path = OwnedObjectPath::try_from(path.clone()).expect("a path");
        let request = object(&connection, path.clone(), REQUEST).await?;
        let mut signals = Signals::subscribe(&request).await?;
        // The name's change and the new owner's answer are both there before the wait looks.
        let second = FakePortal::serve(&bus.address, Opening::Handle);
        second.respond_to(caller, path.as_str(), 0, uris(&["file:///etc/hosts"]));
        Peer::join(&bus).wait_for_bus();
        signals.wait_response(&first_name).await.map(|_| ())
    };
    let answer = run(wait.or(drive(&connection)));
    block_on(end_connection(connection));
    assert_eq!(answer, Err(Failure::Unreadable));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_response_before_the_handle_counts() {
    let (_bus, portal, driver) = served(Opening::ClosedFirst);
    assert_eq!(pick(&driver).answer(), closed());
    driver.wait_for_calls();
    assert_eq!(portal.closes(), 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_cancel_closes_the_dialog() {
    let (bus, portal, driver) = served(Opening::Handle);
    let ticket = pick(&driver);
    let call = portal.wait_open();
    let busy = pick(&driver).answer();
    assert_eq!(busy, Err(ErrorCode::Busy.into()), "one dialog at a time");
    driver.cancel(&ticket);
    let close = portal.wait_close();
    assert_eq!((close.path, close.caller), (call.path, call.caller));
    driver.wait_for_calls();
    assert_eq!(portal.closes(), 0, "closed once");
    // The next pick has a dialog of its own.
    let ticket = pick(&driver);
    portal.respond(&portal.wait_open(), 1, Vec::new());
    assert_eq!(ticket.answer(), closed());
    drop(bus);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_cancel_while_opening_closes_after_the_handle() {
    let (bus, portal, driver) = served(Opening::Held);
    let peer = Peer::join(&bus);
    let ticket = pick(&driver);
    let call = portal.wait_open();
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    // The portal can close a dialog only once it has it. A pick that did not wait for that is off
    // the bus within these turns of the bus's.
    for _ in 0..50 {
        assert_eq!(peer.count_connections(), 3, "the pick still waits");
    }
    assert_eq!(portal.closes(), 0);
    portal.answer_held(&call);
    assert_eq!(portal.wait_close().path, call.path);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn every_hook_returns_while_the_portal_is_silent() {
    let (_bus, portal, driver) = served(Opening::Handle);
    portal.answer_no_close();
    let ticket = pick(&driver);
    portal.wait_open();
    let begun = Instant::now();
    driver.cancel(&ticket);
    portal.wait_close();
    driver.wait_for_hooks();
    // The pick's thread waits for the portal's answer now, and the hooks for nothing.
    assert_eq!(pick(&driver).answer(), Err(ErrorCode::Busy.into()));
    driver.close();
    driver.wait_for_hooks();
    assert!(begun.elapsed() < BOUND);
    driver.wait_for_calls();
    assert!(begun.elapsed() >= BOUND, "the `Close` had its bound");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_ends_the_dialog() {
    let (_bus, portal, driver) = served(Opening::Handle);
    let ticket = pick(&driver);
    let call = portal.wait_open();
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(portal.wait_close().path, call.path);
    assert_eq!(ticket.answer(), Err(PluginError::HostGone));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_leaves_ends_the_pick() {
    let (bus, portal, driver) = served(Opening::Handle);
    let ticket = pick(&driver);
    portal.wait_open();
    drop(portal);
    assert_eq!(ticket.answer(), unreadable());
    let portal = FakePortal::serve(&bus.address, Opening::Handle);
    let ticket = pick(&driver);
    portal.wait_open();
    drop(bus);
    assert_eq!(ticket.answer(), unreadable(), "nor without its bus");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_started_by_the_call_answers() {
    // The bus starts this for the portal's name, and the test serves the portal in its place.
    let folder = TestFolder::new("started");
    let told = folder.0.join("told");
    let told_by = UnixListener::bind(&told).expect("a socket");
    let bus = TestBus::that_starts(|_| {
        format!(
            "/usr/bin/python3 -c \"import socket; \
             socket.socket(socket.AF_UNIX).connect('{}')\"",
            told.display()
        )
    });
    let driver = driver(&bus.address);
    let ticket = pick(&driver);
    let (started_to, started) = mpsc::channel();
    thread::spawn(move || {
        let _ = started_to.send(told_by.accept().is_ok());
    });
    assert_eq!(started.recv_timeout(LONG), Ok(true), "the bus starts it");
    let portal = FakePortal::serve(&bus.address, Opening::Handle);
    portal.respond(&portal.wait_open(), 1, Vec::new());
    assert_eq!(ticket.answer(), closed());
}

#[test]
fn only_the_newest_owner_counts() {
    let name = |name: &'static str| Some(UniqueName::try_from(name).expect("a name"));
    let portal = name(":1.5").expect("a name");
    let has_left = |owners: Vec<Option<UniqueName<'static>>>| {
        let mut owners = stream::iter(owners).chain(stream::pending());
        let left = wait_until_left(&mut owners, &portal);
        block_on(future::poll_once(left)).is_some()
    };
    // An older portal left and the call started this one, before the answer came.
    assert!(!has_left(vec![None, name(":1.5")]));
    assert!(!has_left(vec![]));
    assert!(has_left(vec![name(":1.5"), None]));
    assert!(has_left(vec![name(":1.6")]));
}

#[test]
fn a_panic_under_a_pick_is_unreadable() {
    let answer = run(async { panic!("a test's panic") });
    assert_eq!(answer, Err::<(), _>(Failure::Unreadable));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn picks_leave_nothing_open() {
    if !is_alone("portal::tests::picks_leave_nothing_open") {
        return;
    }
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address, Opening::Handle);
    let driver = driver_bounded(&bus.address, 300);
    let peer = Peer::join(&bus);
    let (sockets, connections) = (open_sockets(), peer.count_connections());
    assert_eq!(connections, 2, "the portal and the peer");
    let begun = Instant::now();
    for round in 0..5 {
        let ticket = pick(&driver);
        portal.respond(&portal.wait_open(), 0, uris(&["file:///etc/hosts"]));
        assert!(ticket.answer().is_ok());
        let ticket = pick(&driver);
        portal.wait_open();
        for name in thread_names() {
            assert!(!is_thread_of_zbus(&name), "a thread of zbus's: {name}");
        }
        driver.cancel(&ticket);
        portal.wait_close();
        driver.wait_for_calls();
        portal.answer_openings(Opening::Error("org.freedesktop.portal.Error.Failed"));
        assert_eq!(pick(&driver).answer(), unreadable());
        portal.wait_open();
        portal.answer_openings(Opening::Handle);
        driver.wait_for_calls();
        assert_eq!(open_sockets(), sockets, "round {round}");
    }
    // Fifteen picks: a connection whose end ran into its bound of 500 ms each time would take 7.5 s.
    assert!(begun.elapsed() < Duration::from_millis(2_500));
    portal.answer_openings(Opening::Held);
    assert_eq!(pick(&driver).answer(), unreadable(), "a pick that ran late");
    // Off the list, so the next wait is for the next pick.
    portal.wait_open();
    portal.answer_openings(Opening::Handle);
    driver.wait_for_calls();
    assert_eq!(open_sockets(), sockets);
    // The bus sees the end of a connection a moment after the half made it.
    let begun = Instant::now();
    while peer.count_connections() > connections {
        assert!(begun.elapsed() < LONG, "a connection of the half's stays");
    }
    // Nor with a bus that stopped answering, once the pick listens on it.
    let ticket = pick(&driver);
    portal.wait_open();
    bus.freeze();
    driver.cancel(&ticket);
    driver.wait_for_calls();
    assert_eq!(open_sockets(), sockets);
}
