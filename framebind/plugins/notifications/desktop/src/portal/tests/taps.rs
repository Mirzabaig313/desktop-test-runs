//! What a post says of a tap, what an app is told that it can hear, and the app that a tap starts.

use framebind_plugin_notifications::platform::{ABILITIES, TAPPED};
use zbus::zvariant::Value;

use super::fake::Keys;
use super::fixture::Peer;
use super::session::{APP, is_app, run_app};
use super::*;
use crate::taps::tests::{call_app, tap_body};

/// The id of an app that listens.
pub(super) const APP_ID: &str = "org.example.App";

/// A bus with a service file for the app, whose program does nothing.
pub(super) fn startable_bus() -> TestBus {
    TestBus::that_starts_for(APP_ID, |_| "/bin/false".to_owned())
}

fn named_desktop_at(address: &Address) -> Desktop {
    Desktop {
        test_id: Some(APP_ID),
        ..desktop_at(address)
    }
}

/// The half of an app with the id [`APP_ID`].
fn named_driver(address: &Address) -> HalfDriver {
    let bus = Bus::At(address.clone());
    drive_engine(NoticeEngine::new(|sink| {
        let notices = notices(named_desktop_at(address), NAME_PREFIX, drop_panic_payload);
        PortalSurface::over(notices, Taps::on(bus, Some(APP_ID), 1_000, false, sink))
    }))
}

fn tells(driver: &HalfDriver) -> bool {
    match driver.call(ABILITIES, Vec::new()).answer().as_deref() {
        Ok([1, 0, 0, tells, 0, 0]) => *tells == 1,
        other => panic!("no abilities: {other:?}"),
    }
}

/// Posts notification `id` and gives its keys, without the two of a tap, and those two.
fn posted_keys(portal: &FakePortal, driver: &HalfDriver, id: u32) -> (Keys, Keys) {
    let _show = post(driver, id, "T");
    let mut added = portal.with(|desk| std::mem::take(&mut desk.added));
    assert_eq!(added.len(), 1, "one post");
    let keys = added.remove(0).keys;
    keys.into_iter()
        .partition(|(key, _)| !key.starts_with("default-action"))
}

/// The two keys of notification `id` with the place 7, as GLib's own portal backend writes them.
fn action_keys(id: u32) -> Keys {
    let action = Value::from("app.framebind-notice");
    let target = Value::from((id, 7_u32));
    let shown = |value: Value<'_>| format!("{} {value}", value.value_signature());
    assert_eq!(target.value_signature().to_string(), "(uu)");
    Keys::from([
        ("default-action".to_owned(), shown(action)),
        ("default-action-target".to_owned(), shown(target)),
    ])
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn only_an_app_that_listens_posts_an_action() {
    let bus = startable_bus();
    let portal = FakePortal::serve(&bus.address);
    let driver = named_driver(&bus.address);
    assert!(tells(&driver), "the bus can start it");
    let (without, none) = posted_keys(&portal, &driver, 3);
    assert_eq!(none, Keys::new(), "a tap would start a second copy");

    let _log = driver.listen();
    driver.wait_for_hooks();
    // The first one waits for the name.
    assert_eq!(
        posted_keys(&portal, &driver, 3),
        (without.clone(), action_keys(3))
    );
    assert!(tells(&driver));
    let (_, other) = posted_keys(&portal, &driver, 23);
    assert_eq!(other, action_keys(23));

    driver.unlisten();
    driver.wait_for_hooks();
    assert_eq!(posted_keys(&portal, &driver, 3), (without, Keys::new()));
}

/// With an action and no service file a tap does nothing at all on GNOME, where one without opens
/// the app.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_service_file_means_no_action() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = named_driver(&bus.address);
    assert!(!tells(&driver));
    let _log = driver.listen();
    driver.wait_for_hooks();
    let (_, action) = posted_keys(&portal, &driver, 3);
    assert_eq!(action, Keys::new());
    assert!(!tells(&driver));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_name_that_is_taken_leaves_posts_working() {
    let bus = startable_bus();
    let portal = FakePortal::serve(&bus.address);
    let other = Peer::join(&bus);
    other.run(async {
        let name = other.connection().request_name(APP_ID);
        name.await
    });
    let driver = named_driver(&bus.address);
    let _log = driver.listen();
    driver.wait_for_hooks();
    let (_, action) = posted_keys(&portal, &driver, 3);
    assert_eq!(action, Keys::new());
    assert!(!tells(&driver));
    assert_eq!(portal.titles(), ["T"]);
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

/// Such a portal has no id for an app that the bus started, whose `clear` would not reach what a run
/// from the menu posted. That matters more than the place of a tap.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_with_no_registry_gets_no_action() {
    for (error, has_action) in [
        ("org.freedesktop.DBus.Error.UnknownMethod", false),
        ("org.freedesktop.DBus.Error.UnknownInterface", false),
        // As to an app in a sandbox, whose id it knows by itself.
        ("org.freedesktop.portal.Error.Failed", true),
    ] {
        let bus = startable_bus();
        let portal = FakePortal::serve(&bus.address);
        portal.with(|desk| desk.registry_error = Some(error));
        let driver = named_driver(&bus.address);
        assert_eq!(tells(&driver), has_action, "{error}");
        let _log = driver.listen();
        driver.wait_for_hooks();
        let (_, action) = posted_keys(&portal, &driver, 3);
        assert_eq!(!action.is_empty(), has_action, "{error}");
        assert_eq!(tells(&driver), has_action, "{error}");
        assert_eq!(portal.titles(), ["T"]);
    }
}

/// The caller of each call that the portal got since the last look.
fn take_callers(portal: &FakePortal) -> Vec<String> {
    portal.with(|desk| std::mem::take(&mut desk.callers))
}

/// The look whether the bus can start the app and the one at the registry are for a question about
/// the abilities. A post finds out about the registry by the registration that it makes anyway.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_show_costs_no_look() {
    let bus = startable_bus();
    let portal = FakePortal::serve(&bus.address);
    let mut has_looked = None;
    let driver = drive_engine(NoticeEngine::new(|sink| {
        let taps = Taps::on(bus.bus(), Some(APP_ID), 1_000, false, sink);
        has_looked = Some(taps.has_looked());
        let desktop = named_desktop_at(&bus.address);
        PortalSurface::over(notices(desktop, NAME_PREFIX, drop_panic_payload), taps)
    }));
    let has_looked = has_looked.expect("the engine makes its surface");
    let _show = post(&driver, 1, "T");
    let calls = take_callers(&portal).len();
    assert_eq!(calls, 2, "the registration and the post");
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
    // Within a second of the removal, whose second one is owed.
    let _show = post(&driver, 1, "T");
    assert!(!has_looked(), "for no show");
    portal.wait_until("the second removal", |desk| {
        desk.removed.len() >= 2 * SLOTS - 1
    });
    take_callers(&portal);
    assert!(tells(&driver));
    assert!(has_looked());
    let calls = take_callers(&portal);
    assert!(
        calls.is_empty(),
        "the posts told of the registry: {calls:?}"
    );
}

const CLOSED_APP: &str = "portal::tests::taps::a_tap_starts_a_closed_app";

/// The value of [`APP`] in the program that the bus starts.
const TAPPED_APP: &str = "tapped";

/// The same for one that starts locked, and listens after the unlock.
const LOCKED_APP: &str = "locked";

/// How long the bus of a locked app waits for its name before it kills it, in milliseconds.
const START_MS: u32 = 1_000;

/// The app, as its host makes it. Started by hand it posts and quits. Started by the bus it posts
/// what it was told of the tap.
fn run_tapped_app() {
    let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    framebind_portal::set_app_id(APP_ID).expect("the first");
    let kind = std::env::var(APP).expect("an app has one");
    if kind == LOCKED_APP {
        // The unlock comes long after the daemon's limit.
        std::thread::sleep(Duration::from_millis(3 * u64::from(START_MS)));
    }
    let log = driver.listen();
    driver.wait_for_hooks();
    if [TAPPED_APP, LOCKED_APP].contains(&kind.as_str()) {
        let told = log.wait_next();
        assert_eq!(told.event, TAPPED);
        let _show = post(&driver, 2, &format!("told {:?}", told.payload));
        assert!(log.take().is_empty(), "once");
    } else {
        let _show = post(&driver, 1, "first");
    }
    driver.close();
    driver.wait_for_hooks();
}

/// A bus that starts the test `test` for the app's name, as the app that `kind` says, and waits
/// `start_ms` for it.
fn bus_with_app(test: &str, kind: &str, start_ms: u32) -> TestBus {
    let program = std::env::current_exe().expect("this test's program");
    // The daemon's own output, which the program would get, is closed.
    TestBus::that_waits_for(start_ms, APP_ID, |_| {
        format!(
            "/bin/sh -c \"{APP}={kind} exec {} --exact --include-ignored {test} >/dev/null 2>&1\"",
            program.display()
        )
    })
}

/// The real half, started by a real `dbus-daemon` from a service file.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_tap_starts_a_closed_app() {
    if is_app() {
        return run_tapped_app();
    }
    let bus = bus_with_app(CLOSED_APP, TAPPED_APP, 120_000);
    let portal = FakePortal::serve(&bus.address);
    assert_eq!(run_app(CLOSED_APP, &bus.address, "GNOME"), Some(0));
    assert_eq!(portal.titles(), ["first"], "it outlives the app");
    let keys = portal.with(|desk| desk.added[0].keys.clone());
    assert_eq!(keys["default-action"], action_keys(1)["default-action"]);

    // What GNOME Shell does with it: the action without its `app.`, and the target as it was.
    let desktop = Peer::join(&bus);
    let body = tap_body("framebind-notice", (1_u32, 7_u32));
    let answered = call_app(desktop.connection(), APP_ID, &body);
    assert!(answered.is_ok(), "{answered:?}");
    portal.wait_until("the app is told", |desk| desk.added.len() == 2);
    let told = format!("told {:?}", [1, 1, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(portal.titles(), ["first", &told]);
}

const STARTS_LOCKED: &str = "portal::tests::taps::a_locked_app_outlives_the_bus_limit";

/// `dbus-daemon` kills the program that it started once its time is over, unless it took its name.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_locked_app_outlives_the_bus_limit() {
    if is_app() {
        return run_tapped_app();
    }
    let bus = bus_with_app(STARTS_LOCKED, LOCKED_APP, START_MS);
    let portal = FakePortal::serve(&bus.address);
    let desktop = Peer::join(&bus);
    let body = tap_body("framebind-notice", (1_u32, 7_u32));
    let answered = call_app(desktop.connection(), APP_ID, &body);
    assert!(answered.is_ok(), "{answered:?}");
    portal.wait_until("the app is told after its unlock", |desk| {
        desk.added.len() == 1
    });
    let told = format!("told {:?}", [1, 1, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(portal.titles(), [told]);
}
