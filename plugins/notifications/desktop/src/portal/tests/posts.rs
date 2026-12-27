//! What a show puts on the bus, what an app is told, and that nothing is left at rest.

use std::collections::HashMap;
use std::os::unix::net::{UnixDatagram, UnixListener};
use std::time::Instant;

use framebind_plugin_notifications::PermissionState;
use framebind_plugin_notifications::platform::{
    ABILITIES, ACCESS, OPEN_SETTINGS, REQUEST_ACCESS, SCHEDULE,
};
use framebind_portal::{PORTAL, PORTAL_PATH};
use zbus::zvariant::Value;

use super::fake::NOTIFICATION;
use super::fixture::{
    LONG, Peer, SilentBus, TestFolder, addresses_of_no_bus, is_alone, open_sockets, thread_names,
    wait_closed,
};
use super::*;

/// Every value that has a type of its own on the bus is given with it.
fn plain_call(peer: &Peer, name: &str, keys: &[(&str, Value<'_>)]) {
    let keys: HashMap<&str, &Value<'_>> = keys.iter().map(|(key, value)| (*key, value)).collect();
    let body = (name, keys);
    let connection = peer.connection();
    peer.run(async {
        let to = Some(PORTAL);
        let interface = Some(NOTIFICATION);
        let call = connection.call_method(to, PORTAL_PATH, interface, "AddNotification", &body);
        call.await
    });
}

/// Each post is compared key by key, value and type, with the one that a direct `zbus` call makes.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_is_what_a_direct_call_makes() {
    let (bus, portal, driver) = served();
    let peer = Peer::join(&bus);
    let title = ("title", Value::from("T"));
    let body = ("body", Value::from("B"));
    let priority = |name: &'static str| ("priority", Value::from(name));
    let hint = |name: &'static str| ("display-hint", Value::from(vec![name]));
    let cases = [
        (
            HIDDEN,
            NORMAL,
            vec![
                title.clone(),
                priority("normal"),
                hint("hide-on-lock-screen"),
            ],
        ),
        (
            UNLESS_HIDDEN,
            SILENT,
            vec![
                title.clone(),
                body.clone(),
                priority("low"),
                hint("hide-content-on-lock-screen"),
            ],
        ),
        (SHOWN, URGENT, vec![title, body, priority("high")]),
    ];
    for (id, (lock_screen, importance, keys)) in (0..).zip(cases) {
        let _show = driver.call(SHOW, content(id, "T", importance, lock_screen));
        driver.wait_for_calls();
        plain_call(&peer, &name(id), &keys);
        let added = portal.with(|desk| std::mem::take(&mut desk.added));
        let [ours, direct] = added.as_slice() else {
            panic!("two posts");
        };
        assert_eq!(ours.name, direct.name);
        assert_eq!(ours.keys, direct.keys, "{lock_screen:?}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_of_version_1_gets_no_hint() {
    let bus = TestBus::start();
    let portal = FakePortal::serve_as(&bus.address, 1, false);
    let driver = driver(&bus.address);
    let _show = driver.call(SHOW, content(3, "T", NORMAL, HIDDEN));
    driver.wait_for_calls();
    assert_eq!(portal.titles(), ["T"]);
    portal.with(|desk| {
        let keys = &desk.added.last().expect("a post").keys;
        // No text either: a locked screen shows what the user lets it.
        assert_eq!(keys.keys().collect::<Vec<_>>(), ["priority", "title"]);
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_id_is_one_notification() {
    for stacks in [false, true] {
        let bus = TestBus::start();
        let portal = FakePortal::serve_as(&bus.address, 2, stacks);
        let driver = drive(surface_on(Desktop {
            stacks_posts: stacks,
            ..desktop_at(&bus.address)
        }));
        for (id, title) in [(7, "first"), (8, "other"), (7, "second")] {
            let _show = driver.call(SHOW, content(id, title, URGENT, SHOWN));
            driver.wait_for_calls();
        }
        let mut titles = portal.titles();
        titles.sort();
        assert_eq!(titles, ["other", "second"], "stacks: {stacks}");
        // Plasma keeps an expired notification in its history, unless it is of low priority.
        let priority = if stacks { "s \"low\"" } else { "s \"high\"" };
        portal.with(|desk| {
            let mut added = desk.added.iter();
            assert!(added.all(|got| got.keys["priority"] == priority));
        });
    }
}

#[test]
fn the_other_calls_say_what_linux_has() {
    let folder = TestFolder::new("answers");
    let [address, ..] = addresses_of_no_bus(&folder);
    let driver = driver(&address);
    let granted = Ok(vec![PermissionState::Granted.to_wire()]);
    for method in [ACCESS, REQUEST_ACCESS] {
        assert_eq!(driver.call(method, Vec::new()).answer(), granted);
    }
    let opened = driver.call(OPEN_SETTINGS, Vec::new());
    assert_eq!(opened.answer(), Ok(vec![0]), "there is no page");
    let abilities = driver.call(ABILITIES, Vec::new());
    assert_eq!(abilities.answer(), Ok(vec![1, 0, 0, 0, 0, 0]));
    // The delay comes behind the id.
    let mut schedule = content(1, "T", NORMAL, SHOWN);
    schedule.splice(5..5, 60_000_u32.to_le_bytes());
    let scheduled = driver.call(SCHEDULE, schedule);
    assert_eq!(scheduled.answer(), Ok(vec![3]), "not on this system");
}

#[test]
fn no_bus_is_notifications_off() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        let driver = driver(&address);
        let shown = show(&driver, 1, "T");
        let cleared = clear(&driver);
        assert_eq!(shown.answer(), Ok(IS_OFF.to_vec()), "{address}");
        assert_eq!(cleared.answer(), Ok(Vec::new()), "nothing is on screen");
    }
    assert!(!folder.0.join("made").exists(), "no address's program runs");
}

/// Only a socket that is not there, or that nobody listens on, says that there is no bus.
#[test]
fn a_bus_that_cannot_be_reached_is_no_missing_one() {
    let folder = TestFolder::new("odd-bus");
    let address = |name: &str| {
        let address = format!("unix:path={}/{name}", folder.0.display());
        address.parse::<Address>().expect("the address parses")
    };
    drop(UnixListener::bind(folder.0.join("left")).expect("the socket binds"));
    let left = driver(&address("left"));
    assert_eq!(clear(&left).answer(), Ok(Vec::new()), "nobody is behind it");
    // One of another kind: neither missing nor refused.
    let _other = UnixDatagram::bind(folder.0.join("other")).expect("the socket binds");
    let other = driver(&address("other"));
    assert!(is_failed(&show(&other, 1, "T").answer()));
    assert!(is_failed(&clear(&other).answer()), "there may be a bus");
}

/// The portal could take the app for another one, whose notifications no removal reaches.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_does_not_know_the_app_gets_no_post() {
    if !is_alone("portal::tests::posts::a_portal_that_does_not_know_the_app_gets_no_post") {
        return;
    }
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver(&bus.address);
    framebind_portal::set_app_id("org.example.App").expect("the first");
    portal.with(|desk| desk.ignores_app = true);
    assert!(is_failed(&show(&driver, 1, "T").answer()));
    assert!(portal.with(|desk| desk.added.is_empty()));
    assert!(
        is_failed(&clear(&driver).answer()),
        "it may have reached nothing"
    );
    assert_eq!(
        take_removed(&portal).len(),
        SLOTS,
        "it goes out all the same"
    );
    portal.with(|desk| desk.ignores_app = false);
    assert_eq!(show(&driver, 1, "T").answer(), Ok(IS_TAKEN.to_vec()));
    assert_eq!(portal.titles(), ["T"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_portal_is_notifications_off() {
    let bus = TestBus::start();
    let driver = driver(&bus.address);
    assert_eq!(show(&driver, 1, "T").answer(), Ok(IS_OFF.to_vec()));
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_refuses_is_notifications_off() {
    let (_bus, portal, driver) = served();
    for error in [TURNED_OFF, NO_PORTAL] {
        portal.with(|desk| desk.adding = Adding::Error(error));
        let shown = show(&driver, 1, "T").answer();
        assert_eq!(shown, Ok(IS_OFF.to_vec()), "{error}");
    }
    portal.with(|desk| desk.adding = Adding::Error("org.example.Error"));
    assert!(is_failed(&show(&driver, 1, "T").answer()));
}

#[test]
fn a_bus_that_does_not_answer_fails_in_time() {
    let bus = SilentBus::new();
    let driver = driver(&bus.address);
    let begun = Instant::now();
    let shown = show(&driver, 1, "T").answer();
    assert!(is_failed(&shown), "{shown:?}");
    assert!(begun.elapsed() >= BOUND);
    wait_closed(bus.wait_taken());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_connection_stays_after_a_post() {
    if !is_alone("portal::tests::posts::no_connection_stays_after_a_post") {
        return;
    }
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let peer = Peer::join(&bus);
    let sockets = open_sockets();
    let driver = driver(&bus.address);
    let log = driver.listen();
    assert_eq!(show(&driver, 1, "T").answer(), Ok(IS_TAKEN.to_vec()));
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
    assert_eq!(show(&driver, 2, "T").answer(), Ok(IS_TAKEN.to_vec()));
    // The clear's second removal goes out, and the engine's threads end by themselves.
    let begun = Instant::now();
    let is_at_work = |name: &String| {
        // Linux keeps 15 bytes of a name. `blocking` makes the socket's connect.
        name.starts_with("framebind-notic") || name.starts_with("blocking")
    };
    while thread_names().iter().any(is_at_work) {
        assert!(begun.elapsed() < LONG, "a thread stays");
        std::thread::yield_now();
    }
    assert_eq!(portal.titles(), ["T"], "what shows needs no connection");
    let mut callers = portal.with(|desk| desk.callers.clone());
    callers.dedup();
    assert!(callers.len() >= 4, "one for each call");
    assert_eq!(peer.count_left(&callers), 0);
    assert_eq!(open_sockets(), sockets);
    for name in thread_names() {
        assert!(!name.starts_with("zbus"), "an executor of zbus's: {name}");
    }
    assert!(log.take().is_empty(), "no tap comes");
}
