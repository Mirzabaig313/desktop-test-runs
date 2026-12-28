//! The half over a portal the test serves on a private bus, and over a bus that never answers.
//!
//! The tests that need `dbus-daemon` (and `setpriv`, which ties it to the test) are ignored by
//! default. Run all on Linux with
//! `cargo test -p framebind-plugin-connectivity-desktop -- --include-ignored`, but for the one that
//! reads the machine's own network.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use framebind_core::plugin::{HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{CHANGED, NetworkSource, STATE};
use framebind_portal::Bus;
use framebind_test::plugin::half::HalfDriver;
use zbus::Address;
use zbus::Variant;

use super::{MAX_STATUS_CALL_MS, PortalSource};
use crate::half::ConnectivityHalf;

mod direct;
mod fake;
/// The private bus and what else the portal's tests share: `framebind-portal`'s own fixture.
#[path = "../../../../../../crates/framebind-portal/tests/fixture/mod.rs"]
mod fixture;

use fake::{
    Answer, FakePortal, bus_that_starts_a_portal, full_status, has_started_portal, signal_change_as,
};
use fixture::{
    LONG, Peer, SilentBus, TestBus, TestFolder, addresses_of_no_bus, is_alone, is_thread_of_zbus,
    lock, open_sockets, thread_names, wait_closed,
};

const BOUND: Duration = Duration::from_millis(MAX_STATUS_CALL_MS as u64);

const ONLINE_BYTES: [u8; 3] = [1, 0, 4];
const METERED_BYTES: [u8; 3] = [1, 1, 4];
const OFFLINE_BYTES: [u8; 3] = [0, 0, 0];

fn online() -> Answer {
    full_status(true, false, 4)
}

fn metered() -> Answer {
    full_status(true, true, 4)
}

fn offline() -> Answer {
    full_status(false, false, 1)
}

fn half(address: &Address) -> ConnectivityHalf {
    let source = PortalSource::on(Bus::At(address.clone()));
    ConnectivityHalf::with_source(Some(source))
}

fn driver(address: &Address) -> HalfDriver {
    HalfDriver::new(Arc::new(half(address)))
}

/// One `state` call's answer.
fn state(driver: &HalfDriver) -> Result<Vec<u8>, PluginError> {
    driver.call(STATE, Vec::new()).answer()
}

/// What a source reports, and on which thread.
type Report = (ThreadId, Option<Connectivity>);

/// A start of `source` whose reports come to the receiver.
fn start(source: &PortalSource) -> Receiver<Report> {
    let (reports_to, reports) = mpsc::channel();
    source
        .start(Arc::new(move |state| {
            let _ = reports_to.send((thread::current().id(), state));
        }))
        .expect("the thread starts");
    reports
}

fn next(reports: &Receiver<Report>) -> Report {
    reports.recv_timeout(LONG).expect("the source reports")
}

#[test]
fn no_bus_is_missing() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        assert_eq!(state(&driver(&address)), Err(PluginError::Missing));
        let source = PortalSource::on(Bus::At(address));
        let reports = start(&source);
        assert_eq!(next(&reports).1, None, "not known, not offline");
        source.stop();
        // The watch ended with the bus; a later listen tries again.
        assert_eq!(next(&start(&source)).1, None);
    }
    assert!(!folder.0.join("made").exists(), "no address's program runs");
}

#[test]
fn a_silent_bus_is_missing_in_time() {
    let bus = SilentBus::new();
    let begun = Instant::now();
    assert_eq!(state(&driver(&bus.address)), Err(PluginError::Missing));
    assert!(begun.elapsed() >= BOUND);
}

#[test]
fn every_hook_returns_while_the_bus_is_silent() {
    let bus = SilentBus::new();
    let driver = driver(&bus.address);
    let read = driver.call(STATE, Vec::new());
    let read_end = bus.wait_taken();
    let begun = Instant::now();
    let _log = driver.listen();
    let watch_end = bus.wait_taken();
    driver.unlisten();
    wait_closed(watch_end);
    // The thread left its wait for the bus, and did not wait out the bound of a dead one.
    assert!(begun.elapsed() < BOUND);
    let _log = driver.listen();
    let watch_end = bus.wait_taken();
    driver.cancel(&read);
    driver.close();
    driver.wait_for_hooks();
    wait_closed(watch_end);
    drop(read_end);
    driver.wait_for_calls();
}

#[test]
fn a_dropped_half_ends_its_watch() {
    // A host whose control thread cannot start drops the half with no `close`.
    let bus = SilentBus::new();
    let half = half(&bus.address);
    half.listen(HalfEvents::new(Arc::new(|_, _| {})));
    let watch_end = bus.wait_taken();
    let begun = Instant::now();
    drop(half);
    wait_closed(watch_end);
    // Ended by the drop, not by the bound of a dead bus.
    assert!(begun.elapsed() < BOUND / 2);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_call_reads_the_portal() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let driver = driver(&bus.address);
    for (answer, bytes) in [
        (online(), ONLINE_BYTES),
        (metered(), METERED_BYTES),
        (full_status(true, false, 3), [0, 0, 4]),
        (offline(), OFFLINE_BYTES),
    ] {
        portal.answer("GetStatus", answer);
        assert_eq!(state(&driver), Ok(bytes.to_vec()));
    }
    let callers: Vec<String> = portal.calls().into_iter().map(|call| call.caller).collect();
    assert_eq!(callers.len(), 4, "one call per read");
    assert_ne!(callers[0], callers[1], "each read ends its connection");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_of_version_2_is_read() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    portal.only_version_2(Answer::Bool(true), Answer::Bool(true), Answer::U32(4));
    let driver = driver(&bus.address);
    assert_eq!(state(&driver), Ok(METERED_BYTES.to_vec()));
    let mut methods: Vec<String> = portal.calls().into_iter().map(|call| call.method).collect();
    methods.sort_unstable();
    let expected = ["GetAvailable", "GetConnectivity", "GetMetered", "GetStatus"];
    assert_eq!(methods, expected);

    let (yes, no, full) = (Answer::Bool(true), Answer::Bool(false), Answer::U32(4));
    for (available, metered, connectivity) in [
        (Answer::U32(1), no.clone(), full.clone()),
        (yes.clone(), Answer::Text("no"), full.clone()),
        (yes.clone(), no.clone(), yes.clone()),
        (yes.clone(), no.clone(), Answer::U32(0)),
        (yes.clone(), Answer::Empty, full.clone()),
        (Answer::Error("org.example.Refused"), no, full),
    ] {
        portal.only_version_2(available, metered, connectivity);
        assert_eq!(state(&driver), Err(PluginError::Missing));
    }
}

/// Answers of `GetStatus` that tell no state.
fn broken_answers() -> Vec<Answer> {
    let with = |key: &'static str, value: Variant<'static>| {
        let Answer::Status(mut status) = online() else {
            unreachable!("a status is made of its values");
        };
        status.retain(|(name, _)| *name != key);
        status.push((key, value));
        Answer::Status(status)
    };
    let without = |key: &'static str| {
        let Answer::Status(mut status) = online() else {
            unreachable!("a status is made of its values");
        };
        status.retain(|(name, _)| *name != key);
        Answer::Status(status)
    };
    vec![
        with("available", Variant::U32(1)),
        with("metered", Variant::from("yes")),
        with("connectivity", Variant::I32(4)),
        with("connectivity", Variant::U64(4)),
        with("connectivity", Variant::Variant(Box::new(Variant::U32(4)))),
        with("connectivity", Variant::U32(0)),
        with("connectivity", Variant::U32(5)),
        with("available", Variant::Bool(false)),
        without("available"),
        without("metered"),
        without("connectivity"),
        Answer::Status(Vec::new()),
        Answer::U32(4),
        Answer::Text("online"),
        Answer::Empty,
        // A sandboxed app with no network permission.
        Answer::Error("org.freedesktop.portal.Error.NotAllowed"),
        Answer::Error("org.freedesktop.DBus.Error.UnknownMethod"),
    ]
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_broken_answer_is_missing() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let driver = driver(&bus.address);
    for (number, answer) in broken_answers().into_iter().enumerate() {
        portal.answer("GetStatus", answer);
        let answer = state(&driver);
        assert_eq!(answer, Err(PluginError::Missing), "answer {number}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_bus_with_no_portal_is_missing() {
    let bus = TestBus::start();
    let driver = driver(&bus.address);
    assert_eq!(state(&driver), Err(PluginError::Missing));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_watch_follows_the_portal() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let driver = driver(&bus.address);
    let log = driver.listen();
    let sent = log.wait_next();
    assert_eq!((sent.event, sent.payload), (CHANGED, ONLINE_BYTES.to_vec()));
    portal.answer("GetStatus", metered());
    portal.signal_changes(1);
    assert_eq!(log.wait_next().payload, METERED_BYTES);
    portal.calls();
    assert_eq!(state(&driver), Ok(METERED_BYTES.to_vec()));
    assert!(portal.calls().is_empty(), "a watched call asks nothing");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_broken_answer_while_watched_is_not_known() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let reports = start(&source);
    assert!(next(&reports).1.is_some_and(|state| state.online));
    portal.answer("GetStatus", full_status(true, false, 9));
    portal.signal_changes(1);
    assert_eq!(next(&reports).1, None);
    portal.answer("GetStatus", online());
    portal.signal_changes(1);
    assert!(next(&reports).1.is_some_and(|state| state.online));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_burst_of_changes_ends_at_the_newest() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, Answer::Silent);
    let driver = driver(&bus.address);
    let log = driver.listen();
    portal.wait_call();
    // The first read waits for its answer while more signals come than `zbus` queues (64).
    portal.signal_changes(200);
    portal.answer("GetStatus", metered());
    portal.signal_changes(1);
    assert_eq!(log.wait_next().payload, METERED_BYTES);
    assert_eq!(log.take(), Vec::new(), "nothing older before it");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_left_is_not_known() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let reports = start(&source);
    assert!(next(&reports).1.is_some_and(|state| state.online));
    drop(portal);
    assert_eq!(next(&reports).1, None, "not known, not offline");
    // One that comes back is read again, and its signals are heard.
    let portal = FakePortal::serve(&bus, offline());
    assert!(next(&reports).1.is_some_and(|state| !state.online));
    portal.answer("GetStatus", online());
    portal.signal_changes(1);
    assert!(next(&reports).1.is_some_and(|state| state.online));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_bus_that_ends_is_not_known() {
    let bus = TestBus::start();
    let _portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let reports = start(&source);
    assert!(next(&reports).1.is_some_and(|state| state.online));
    drop(bus);
    // A read that ran as the bus ended can report before the end does.
    while next(&reports).1.is_some() {}
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn every_hook_returns_while_the_portal_is_silent() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, Answer::Silent);
    let driver = driver(&bus.address);
    let read = driver.call(STATE, Vec::new());
    portal.wait_call();
    let begun = Instant::now();
    let _log = driver.listen();
    portal.wait_call();
    driver.unlisten();
    let _log = driver.listen();
    driver.cancel(&read);
    driver.close();
    driver.wait_for_hooks();
    // The hooks waited for none of the two calls, whose bound is not over.
    assert!(begun.elapsed() < BOUND);
    driver.wait_for_calls();
}

/// A start of `source` whose first report parks its thread until the sender sends; the receiver
/// tells that it is there, and on which thread.
fn start_parked(source: &PortalSource) -> (Receiver<ThreadId>, Sender<()>) {
    let (entered_to, entered) = mpsc::channel();
    let (release_to, release) = mpsc::channel::<()>();
    let release = Mutex::new(release);
    source
        .start(Arc::new(move |_| {
            let _ = entered_to.send(thread::current().id());
            let _ = lock(&release).recv_timeout(LONG);
        }))
        .expect("the thread starts");
    (entered, release_to)
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_quick_relisten_takes_the_thread_over() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let (entered, release) = start_parked(&source);
    let first = entered.recv_timeout(LONG).expect("the first report");
    // The thread sees neither the stop nor the start before both are done.
    source.stop();
    let reports = start(&source);
    release.send(()).expect("the first report waits");
    let (second, state) = next(&reports);
    assert!(state.is_some_and(|state| state.online));
    assert_eq!(first, second, "one thread");
    let mut callers: Vec<String> = portal.calls().into_iter().map(|call| call.caller).collect();
    assert_eq!(callers.len(), 2, "each listen has a read of its own");
    callers.dedup();
    assert_eq!(callers.len(), 1, "one connection");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_relisten_at_the_threads_end_keeps_it() {
    let bus = TestBus::start();
    let _portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let (leaving_to, leaving) = mpsc::channel();
    let (release_to, release) = mpsc::channel::<()>();
    *lock(&source.watch.at_leave) = Some(Box::new(move || {
        let _ = leaving_to.send(());
        let _ = release.recv_timeout(LONG);
    }));
    let (first, _) = next(&start(&source));
    source.stop();
    leaving.recv_timeout(LONG).expect("the thread is to end");
    let reports = start(&source);
    release_to.send(()).expect("the thread waits");
    let (second, state) = next(&reports);
    assert!(state.is_some_and(|state| state.online));
    assert_eq!(first, second, "one thread");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_panicked_report_does_not_end_the_watch() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, offline());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let (reports_to, reports) = mpsc::channel();
    source
        .start(Arc::new(move |state| {
            let state = state.expect("the portal answers");
            let _ = reports_to.send(state.online);
            assert!(state.online, "a test's panic in the report");
        }))
        .expect("the thread starts");
    assert_eq!(reports.recv_timeout(LONG), Ok(false));
    portal.answer("GetStatus", online());
    portal.signal_changes(1);
    assert_eq!(reports.recv_timeout(LONG), Ok(true));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_executor_thread_of_zbus_runs() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let driver = driver(&bus.address);
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, ONLINE_BYTES);
    let watching = thread_names();
    assert!(
        watching.iter().any(|name| name == "framebind-conne"),
        "the watch's thread has its name: {watching:?}"
    );
    driver.unlisten();
    driver.wait_for_hooks();
    portal.answer("GetStatus", Answer::Silent);
    portal.calls();
    let read = driver.call(STATE, Vec::new());
    portal.wait_call();
    let reading = thread_names();
    for name in watching.iter().chain(&reading) {
        assert!(!is_thread_of_zbus(name), "a thread of zbus's: {name}");
    }
    assert_eq!(read.answer(), Err(PluginError::Missing));
}

/// Tells on the receiver when the thread's connection ended, before it decides to end.
fn tell_at_leave(source: &PortalSource) -> Receiver<()> {
    let (leaving_to, leaving) = mpsc::channel();
    *lock(&source.watch.at_leave) = Some(Box::new(move || {
        let _ = leaving_to.send(());
    }));
    leaving
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_connection_outlives_its_use() {
    if !is_alone("portal::tests::no_connection_outlives_its_use") {
        return;
    }
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let peer = Peer::join(&bus);
    let before = open_sockets();
    // The sockets more than before, and the callers still on the bus.
    let left = || {
        let callers: Vec<String> = portal.calls().into_iter().map(|call| call.caller).collect();
        assert!(!callers.is_empty(), "the portal was called");
        (open_sockets() - before, peer.count_left(&callers))
    };

    let source = PortalSource::on(Bus::At(bus.address.clone()));
    for _ in 0..10 {
        let ended = tell_at_leave(&source);
        assert!(next(&start(&source)).1.is_some());
        source.stop();
        ended.recv_timeout(LONG).expect("the watch ends");
    }
    let after_watches = left();

    let ended = tell_at_leave(&source);
    assert!(next(&start(&source)).1.is_some());
    drop(source);
    ended.recv_timeout(LONG).expect("the watch ends");
    let after_drop = left();

    let source = PortalSource::on(Bus::At(bus.address.clone()));
    for _ in 0..10 {
        source.read().expect("the portal answers");
    }
    let after_reads = left();
    assert_eq!(
        [after_watches, after_drop, after_reads],
        [(0, 0); 3],
        "(sockets, connections) after 10 watches, the half's drop and 10 reads"
    );
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_late_answer_is_reported() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, Answer::Held);
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let reports = start(&source);
    assert_eq!(next(&reports).1, None, "no answer within the bound");
    portal.answer_held(online());
    assert!(next(&reports).1.is_some_and(|state| state.online));
    assert_eq!(portal.calls().len(), 1, "the one call was answered");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_listen_starts_the_portal() {
    let bus = bus_that_starts_a_portal();
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    assert_eq!(next(&start(&source)).1, None, "the program is no portal");
    assert!(has_started_portal(&bus));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_left_is_not_started() {
    let bus = bus_that_starts_a_portal();
    let portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    // The thread is held in its first report while a change and the portal's end queue up.
    let (entered, release) = start_parked(&source);
    entered.recv_timeout(LONG).expect("the first report");
    portal.signal_changes(1);
    let name = portal.name();
    drop(portal);
    let left = Peer::join(&bus).count_left(&[name]);
    assert_eq!(left, 0, "the portal left the bus");
    release.send(()).expect("the first report waits");
    entered
        .recv_timeout(LONG)
        .expect("the portal's end is reported");
    // The change is still to be handled, before a next portal comes.
    release.send(()).expect("the second report waits");
    let _next = FakePortal::serve(&bus, online());
    entered.recv_timeout(LONG).expect("the next report");
    drop(release);
    assert!(!has_started_portal(&bus), "a change starts no portal");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_strangers_signal_is_not_heard() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, online());
    let source = PortalSource::on(Bus::At(bus.address.clone()));
    let reports = start(&source);
    assert!(next(&reports).1.is_some());
    portal.wait_call();
    signal_change_as(&Peer::join(&bus));
    assert!(portal.is_left_alone(), "a stranger's signal causes no call");
    // The portal's own does.
    portal.signal_changes(1);
    portal.wait_call();
}
