//! When there is a thread and a connection, and when there is none. Each test that counts them runs
//! in a process of its own.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use framebind_portal::notification::testing;
use zbus::fdo::DBusProxy;

use super::super::line::{self, MAX_QUEUED_CALLS, MIN_TAP_INTERVAL_MS};
use super::super::{End, MAX_RETURNS, MAX_STANDING_WAIT_MS, Standing};
use super::fixture::{
    LONG, SilentBus, TestFolder, addresses_of_no_bus, is_alone, lock, open_sockets, thread_names,
    wait_closed,
};
use super::*;

/// The threads of the half and its engine. Linux keeps 15 bytes of a name.
fn half_threads() -> usize {
    let names = thread_names().into_iter();
    names
        .filter(|name| name.starts_with("framebind-notic"))
        .count()
}

/// Waits until the half has `count` threads: the engine's end by themselves.
fn wait_for_threads(count: usize) {
    let begun = Instant::now();
    while half_threads() != count {
        assert!(begun.elapsed() < LONG, "{} threads", half_threads());
        std::thread::yield_now();
    }
}

/// Waits until this process has `count` sockets.
fn wait_for_sockets(count: usize) {
    let begun = Instant::now();
    while open_sockets() != count {
        assert!(begun.elapsed() < LONG, "{} sockets", open_sockets());
        std::thread::yield_now();
    }
}

fn wait_until_told(driver: &App) {
    let begun = Instant::now();
    while !tells(driver) {
        assert!(begun.elapsed() < LONG, "the app has its name again");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_thread_ends_at_unlisten_and_close() {
    if !is_alone("taps::tests::threads::the_thread_ends_at_unlisten_and_close") {
        return;
    }
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let sockets = open_sockets();
    for ending in 0..3 {
        let driver = driver(&bus);
        assert!(tells(&driver));
        wait_for_threads(0);
        assert_eq!(
            open_sockets(),
            sockets,
            "nothing for an app that does not listen"
        );
        let log = driver.listen();
        driver.wait_for_hooks();
        assert!(tells(&driver));
        wait_for_threads(1);
        assert_eq!(open_sockets(), sockets + 1);
        assert!(tap(&desktop, 1, 1));
        assert_eq!(log.wait_next(), told(1, 1));
        match ending {
            0 => driver.unlisten(),
            1 => driver.close(),
            _ => {}
        }
        if ending < 2 {
            driver.wait_for_hooks();
            wait_for_threads(0);
            wait_for_sockets(sockets);
        }
        drop(driver);
        wait_for_threads(0);
        wait_for_sockets(sockets);
    }
    // With no engine to stop them.
    let taps = taps_on(bus.bus(), 1_000, false);
    taps.start();
    assert!(taps.can_tell());
    wait_for_threads(1);
    drop(taps);
    wait_for_threads(0);
    wait_for_sockets(sockets);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_listener_comes_and_goes() {
    if !is_alone("taps::tests::threads::a_listener_comes_and_goes") {
        return;
    }
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let sockets = open_sockets();
    let driver = driver(&bus);
    for turn in 0..50 {
        let _log = driver.listen();
        if turn % 3 == 0 {
            driver.wait_for_hooks();
            assert!(tells(&driver));
        }
        driver.unlisten();
    }
    let log = driver.listen();
    driver.wait_for_hooks();
    assert!(tells(&driver));
    wait_for_threads(1);
    wait_for_sockets(sockets + 1);
    assert!(tap(&desktop, 3, 4));
    assert_eq!(log.wait_next(), told(3, 4));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_app_that_the_bus_cannot_start_has_no_thread() {
    if !is_alone("taps::tests::threads::an_app_that_the_bus_cannot_start_has_no_thread") {
        return;
    }
    let bus = TestBus::start();
    let desktop = Peer::join(&bus);
    let sockets = open_sockets();
    let driver = driver(&bus);
    let _log = driver.listen();
    driver.wait_for_hooks();
    assert!(!tells(&driver));
    wait_for_threads(0);
    wait_for_sockets(sockets);
    let has_owner = desktop.run(async {
        let bus = DBusProxy::new(desktop.connection()).await?;
        let name = zbus::names::BusName::try_from(APP_ID)?;
        Ok(bus.name_has_owner(name).await?)
    });
    assert!(!has_owner);
}

/// How often the threads of this process went to sleep and were woken, the test's own left out.
fn switches() -> Vec<(String, String)> {
    let own = std::fs::read_link("/proc/thread-self").expect("Linux says which it is");
    let own = own.file_name().expect("its number").to_owned();
    let tasks = std::fs::read_dir("/proc/self/task").expect("Linux lists the threads");
    let mut all: Vec<_> = tasks
        .filter_map(Result::ok)
        .filter(|task| task.file_name() != own)
        .filter_map(|task| {
            let status = std::fs::read_to_string(task.path().join("status")).ok()?;
            let lines = status.lines().filter(|line| line.contains("ctxt_switches"));
            let name = status.lines().next()?.to_owned();
            Some((name, lines.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    all.sort();
    all
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_thread_sleeps_at_rest() {
    if !is_alone("taps::tests::threads::the_thread_sleeps_at_rest") {
        return;
    }
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    driver.wait_for_hooks();
    assert!(tells(&driver));
    assert!(tap(&desktop, 1, 1));
    assert_eq!(log.wait_next(), told(1, 1));
    // The socket's `connect` ran on a thread that ends after half a second.
    let begun = Instant::now();
    while thread_names()
        .iter()
        .any(|name| name.starts_with("blocking"))
    {
        assert!(begun.elapsed() < LONG, "that thread stays");
        std::thread::yield_now();
    }
    wait_for_threads(1);
    // What the last steps set off is over at some point, and then nothing runs. Rest has no event
    // to wait for, so this looks at a stretch of real time.
    let begun = Instant::now();
    loop {
        let before = switches();
        std::thread::sleep(Duration::from_millis(500));
        if switches() == before {
            assert!(
                before
                    .iter()
                    .any(|(name, _)| name.contains("framebind-notic"))
            );
            return;
        }
        assert!(begun.elapsed() < LONG, "a thread wakes at rest");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_bus_that_restarts_has_the_app_again() {
    let mut bus = startable_bus();
    let driver = driver_at(&bus.lasting_address(), 20);
    let log = driver.listen();
    driver.wait_for_hooks();
    assert!(tells(&driver));
    bus.restart();
    // The half can still go by the old bus when this one is there: a tap is made until it is taken.
    let desktop = Peer::join(&bus);
    let begun = Instant::now();
    while !tap(&desktop, 1, 2) {
        assert!(begun.elapsed() < LONG, "the app has its name again");
    }
    wait_until_told(&driver);
    assert_eq!(log.wait_next(), told(1, 2));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_bus_that_stays_away_is_looked_for_at_the_next_post() {
    if !is_alone("taps::tests::threads::a_bus_that_stays_away_is_looked_for_at_the_next_post") {
        return;
    }
    let mut bus = startable_bus();
    let driver = driver_at(&bus.lasting_address(), 1);
    let _log = driver.listen();
    driver.wait_for_hooks();
    assert!(tells(&driver));
    let begun = Instant::now();
    bus.stop();
    wait_for_threads(0);
    let waits = Duration::from_millis((1 << MAX_RETURNS) - 1);
    assert!(begun.elapsed() >= waits, "it looked for it");
    bus.restart();
    wait_until_told(&driver);
}

/// A stop ends the thread wherever it waits.
#[test]
fn a_stop_ends_a_wait_for_a_silent_bus() {
    let bus = SilentBus::new();
    let driver = driver_at(&bus.address, 1_000);
    let _log = driver.listen();
    let taken = bus.wait_taken();
    let begun = Instant::now();
    driver.wait_for_hooks();
    driver.unlisten();
    driver.wait_for_hooks();
    wait_closed(taken);
    assert!(
        begun.elapsed() < Duration::from_millis(1_500),
        "not at the bound"
    );
}

fn taps_on(bus: Bus, first_wait_ms: u32, is_bus_started: bool) -> Taps {
    let app_id = Some(APP_ID);
    Taps::on(bus, app_id, first_wait_ms, is_bus_started, unheard_sink())
}

/// While the thread waits for a lost bus, a post has no action, and does not wait either.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_lost_bus_tells_of_no_tap() {
    let mut bus = startable_bus();
    let taps = taps_on(bus.bus(), 60_000, false);
    taps.start();
    assert!(taps.can_tell());
    bus.stop();
    let begun = Instant::now();
    while taps.can_tell() {
        assert!(begun.elapsed() < LONG, "the bus is gone");
    }
    let state = taps.shared.lock();
    assert!(state.has_thread && state.standing == Standing::NotTold);
}

/// Has the thread wait at the end of its connection until the test lets it go on.
fn hold_at_leave(taps: &Taps) -> (Receiver<()>, Sender<()>) {
    let (arrived_to, arrived) = mpsc::channel();
    let (go_to, go) = mpsc::channel();
    *lock(&taps.shared.at_leave) = Some(Box::new(move || {
        let _ = arrived_to.send(());
        let _ = go.recv_timeout(LONG);
    }));
    (arrived, go_to)
}

/// A new listen meets the thread of the old one, whose connection had the name and is gone.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_new_listen_goes_by_no_old_answer() {
    let bus = startable_bus();
    let other = Peer::join(&bus);
    let taps = taps_on(bus.bus(), 1_000, false);
    let (arrived, go_on) = hold_at_leave(&taps);
    taps.start();
    assert!(taps.can_tell());
    taps.stop();
    arrived.recv_timeout(LONG).expect("the thread stops");
    other.run(async { other.connection().request_name(APP_ID).await });
    taps.start();
    let begun = Instant::now();
    assert!(!taps.can_tell(), "nobody asked the bus since");
    let bound = Duration::from_millis(MAX_STANDING_WAIT_MS.into());
    assert!(begun.elapsed() >= bound, "it waits for the answer");
    assert!(begun.elapsed() < 2 * bound, "and no longer");
    go_on.send(()).expect("the thread waits");
    assert!(!taps.can_tell(), "the name is another's");
}

/// The thread is about to end, since the bus could not start the app, and the app listens anew.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_new_listen_is_not_lost_with_the_thread() {
    let bus = TestBus::start();
    let taps = taps_on(bus.bus(), 1_000, false);
    let (arrived, go_on) = hold_at_leave(&taps);
    taps.start();
    arrived.recv_timeout(LONG).expect("the bus cannot start it");
    taps.stop();
    taps.start();
    let (looked_again, _go_on) = hold_at_leave(&taps);
    go_on.send(()).expect("the thread waits");
    let again = looked_again.recv_timeout(LONG);
    again.expect("the new listen gets a look of its own");
}

#[test]
fn a_stop_ends_the_wait_of_a_post() {
    let bus = SilentBus::new();
    let taps = taps_on(Bus::At(bus.address.clone()), 1_000, false);
    taps.start();
    let _taken = bus.wait_taken();
    let begun = Instant::now();
    std::thread::scope(|scope| {
        let post = scope.spawn(|| taps.can_tell());
        // The post waits by then, as far as a test can know. A stop that comes sooner proves less
        // and fails nothing.
        std::thread::sleep(Duration::from_millis(100));
        taps.stop();
        assert!(!post.join().expect("no panic"));
    });
    let bound = Duration::from_millis(MAX_STANDING_WAIT_MS.into());
    assert!(begun.elapsed() < bound, "not at the bound");
}

/// Work that is always ready does not come before a stop.
#[test]
fn a_stop_is_looked_at_first() {
    let folder = TestFolder::new("stop");
    let address = addresses_of_no_bus(&folder).swap_remove(0);
    let taps = taps_on(Bus::At(address), 1_000, false);
    assert_eq!(taps.shared.until_stopped(async { 7 }), Err(End::Stopped));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn few_messages_wait_for_the_thread() {
    let bus = startable_bus();
    let connection = bounded(line::connect(&bus.bus())).expect("the bus takes it");
    assert_eq!(connection.max_queued().get(), MAX_QUEUED_CALLS);
    bounded(framebind_portal::end_connection(connection));
}

/// `dbus-daemon` ends a program that it started and that has not taken its name in time, so the name
/// comes before the listener. It stays when the listener goes, and ends with the half.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_app_that_the_bus_started_holds_its_name() {
    if !is_alone("taps::tests::threads::an_app_that_the_bus_started_holds_its_name") {
        return;
    }
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let sockets = open_sockets();
    let app = app_over(&bus.address, |sink| {
        Taps::on(bus.bus(), Some(APP_ID), 1_000, true, sink)
    });
    let begun = Instant::now();
    while !tap(&desktop, 1, 1) {
        assert!(begun.elapsed() < LONG, "it takes the name with no listener");
    }
    assert!(tap(&desktop, 2, 2));
    // The newest goes to the engine when its time is over, and waits for the app there.
    std::thread::sleep(Duration::from_millis(2 * u64::from(MIN_TAP_INTERVAL_MS)));
    let log = app.listen();
    app.wait_for_hooks();
    assert_eq!(log.wait_next(), told(2, 2));
    assert!(log.take().is_empty(), "the older one is gone");
    app.unlisten();
    app.wait_for_hooks();
    assert!(tap(&desktop, 3, 3), "the name is there still");
    assert_eq!(app.listen().wait_next(), told(3, 3));
    app.close();
    app.wait_for_hooks();
    wait_for_threads(0);
    wait_for_sockets(sockets);

    // By the surface's own close, before anything of it drops.
    let taps = taps_on(bus.bus(), 1_000, true);
    let notices = notices(
        testing::desktop(bus.bus(), "app"),
        "test",
        drop_panic_payload,
    );
    let surface = PortalSurface::over(notices, taps);
    while !tap(&desktop, 4, 4) {
        assert!(begun.elapsed() < LONG, "it takes the name");
    }
    surface.close();
    wait_for_threads(0);
    wait_for_sockets(sockets);
}
