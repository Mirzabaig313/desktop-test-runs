//! What a remove and a clear reach, and that no further call of the app is needed for it.

use std::time::Instant;

use framebind_plugin_notifications::platform::{NoticeSurface, Removal, SurfaceError};

use super::*;

/// Longer than a post's own call takes, and shorter than a removal is held back.
const SLOW: Duration = Duration::from_millis(400);

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_reaches_an_earlier_runs_names() {
    let (bus, portal, first_run) = served();
    for id in [0, 11, 23] {
        let _show = post(&first_run, id, "old");
    }
    first_run.close();
    first_run.wait_for_hooks();
    drop(first_run);
    assert_eq!(portal.titles().len(), 3, "a notification outlives its app");
    assert!(take_removed(&portal).is_empty(), "the close removed none");
    let next_run = driver(&bus.address);
    assert_eq!(clear(&next_run).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
    assert_eq!(take_removed(&portal), every_name());
}

/// The portal's answer says nothing of the screen, so the engine is told that it was asked and no
/// more.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_is_never_a_proof() {
    let bus = TestBus::start();
    let surface = surface_on(desktop_at(&bus.address));
    let ids = [3, 8].map(NotificationId::new);
    let nothing = surface.remove_shown(&ids);
    assert_eq!(nothing, Ok(Removal::Done), "no portal, and nothing posted");
    let portal = FakePortal::serve(&bus.address);
    for _ in 0..2 {
        assert_eq!(surface.remove_shown(&ids), Ok(Removal::Asked));
    }
    assert_eq!(surface.remove_scheduled(&ids), Ok(()));
    portal.with(|desk| desk.removing = Removing::Error("org.example.Error"));
    let failed = surface.remove_shown(&ids);
    assert_eq!(failed, Err(SurfaceError::Failed));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_remove_reaches_its_own_id_alone() {
    let (_bus, portal, driver) = served();
    let _shows = [4, 5].map(|id| post(&driver, id, "T"));
    assert_eq!(remove(&driver, 4).answer(), Ok(Vec::new()));
    let left = portal.screen();
    assert_eq!(left, [(name(5), "T".to_owned())]);
    assert_eq!(take_removed(&portal), [name(4)]);
}

/// A desktop that has no number for the post before some time: a removal that comes sooner makes it
/// forget the name, and the notification stays for good.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_right_behind_a_post_reaches_it() {
    for stacks in [false, true] {
        let bus = TestBus::start();
        let portal = FakePortal::serve_as(&bus.address, 2, stacks);
        portal.with(|desk| desk.number_after = SLOW);
        let driver = drive(surface_on(Desktop {
            stacks_posts: stacks,
            ..desktop_at(&bus.address)
        }));
        let _show = show(&driver, 1, "first");
        assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
        assert!(portal.titles().is_empty(), "stacks: {stacks}");
        let _show = show(&driver, 2, "second");
        let _update = show(&driver, 2, "third");
        assert_eq!(remove(&driver, 2).answer(), Ok(Vec::new()));
        assert!(portal.titles().is_empty(), "stacks: {stacks}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_that_a_clear_overtook_is_removed() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.adding = Adding::Overtaken(1));
    let _overtaken = show(&driver, 1, "overtaken");
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
    portal.with(|desk| desk.adding = Adding::Works);
    let _newer = post(&driver, 2, "newer");
    portal.pass(1);
    assert_eq!(portal.titles().len(), 2, "it came after the clear");
    portal.wait_until("no further call is needed", |desk| desk.count_of(1) == 0);
    let titles = portal.titles();
    assert_eq!(titles, ["newer"], "the second removal leaves the newer one");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_that_failed_is_made_again() {
    let (_bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    for error in [
        "org.example.Error",
        NO_PORTAL,
        // The bus's, for a portal that is there and does not start.
        "org.freedesktop.DBus.Error.Spawn.ChildExited",
    ] {
        portal.with(|desk| desk.removing = Removing::Error(error));
        assert!(is_failed(&clear(&driver).answer()), "{error}");
    }
    assert_eq!(portal.titles(), ["T"]);
    portal.with(|desk| desk.removing = Removing::Works);
    portal.wait_until("no further call is needed", |desk| desk.count_of(1) == 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_waits_for_a_portal_that_left() {
    let (_bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    portal.leave();
    assert!(is_failed(&clear(&driver).answer()), "it may be on screen");
    portal.come_back();
    portal.wait_until("the one that came back removes it", |desk| {
        desk.count_of(1) == 0
    });
}

/// The portal had the removals, and nobody knows what became of them. The next one is asked, and
/// with none the clear is not over.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_that_a_leaving_portal_read_is_made_again() {
    let (bus, portal, first_run) = served();
    let _show = post(&first_run, 9, "old");
    drop(first_run);
    let next_run = driver(&bus.address);
    let earlier = portal.with(|desk| {
        desk.is_frozen = true;
        desk.callers.len()
    });
    let cleared = clear(&next_run);
    portal.wait_until("it has the removals", |desk| {
        desk.callers.len() == earlier + SLOTS
    });
    portal.leave();
    assert!(is_failed(&cleared.answer()), "nothing says that it is gone");
    assert!(is_failed(&clear(&next_run).answer()), "also the next time");
    assert_eq!(portal.titles(), ["old"]);
    portal.come_back();
    portal.wait_until("no further call is needed", |desk| desk.count_of(9) == 0);
}

/// What no half can do: the portal that came back knows nothing of what is on screen, and says that
/// the removal is done.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_does_not_reach_what_a_restarted_portal_forgot() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.forgets = true);
    let _old = post(&driver, 1, "old");
    portal.come_back();
    let _new = post(&driver, 2, "new");
    assert_eq!(clear(&driver).answer(), Ok(Vec::new()));
    assert_eq!(portal.titles(), ["old"]);
}

/// A portal that does not start can have left what an earlier run posted.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_at_the_start_waits_for_a_portal_that_does_not_start() {
    let (bus, portal, first_run) = served();
    let _show = post(&first_run, 9, "old");
    drop(first_run);
    let error = "org.freedesktop.systemd1.UnitMasked";
    portal.with(|desk| desk.removing = Removing::Error(error));
    let next_run = driver(&bus.address);
    assert!(is_failed(&clear(&next_run).answer()));
    portal.with(|desk| desk.removing = Removing::Works);
    portal.wait_until("no further call is needed", |desk| desk.count_of(9) == 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_of_a_portal_that_does_not_read_fails_in_time() {
    let (_bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    portal.with(|desk| desk.is_frozen = true);
    let begun = Instant::now();
    assert!(is_failed(&clear(&driver).answer()));
    assert!(begun.elapsed() >= BOUND);
    portal.settle();
    assert_eq!(portal.titles(), ["T"], "the caller is gone by then");
    portal.wait_until("the engine asks again", |desk| desk.count_of(1) == 0);
}
