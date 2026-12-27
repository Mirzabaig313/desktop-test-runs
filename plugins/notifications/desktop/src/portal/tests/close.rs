//! The close: what is still owed goes before the app is gone, and nothing is waited for longer than
//! the app has.

use std::time::Instant;

use framebind_plugin_notifications::platform::testing::late_post;
use framebind_plugin_notifications::platform::{NoticeSurface, PostedNotification, SurfaceError};

use super::fixture::{LONG, Peer};
use super::session::{is_app, run_app};
use super::*;

/// How soon the notification server's number is there: within the 200 ms that a removal is held
/// back at the close.
const SLOW: Duration = Duration::from_millis(150);

/// How often a check is made whose limit is one of time, and how often it holds at least. Others use
/// the machine too, and one of the five may be held up.
const TRIES: usize = 5;
const MIN_HELD: usize = 4;

/// Checks that `holds`, which tells what it saw, is true in all of the tries but one.
fn assert_holds_mostly<T: std::fmt::Debug>(mut holds: impl FnMut() -> (bool, T)) {
    let tries: Vec<(bool, T)> = (0..TRIES).map(|_| holds()).collect();
    let held = tries.iter().filter(|(holds, _)| *holds).count();
    assert!(held >= MIN_HELD, "{held} of {TRIES}: {tries:?}");
}

/// The exit code of an app that came to its end.
const QUIT: i32 = 77;

const QUITTING_APP: &str = "portal::tests::close::an_app_that_clears_and_quits_leaves_nothing";

/// Posts, clears and ends its process as soon as the close returned.
fn quit_behind_a_clear() -> ! {
    framebind_portal::set_app_id("org.example.App").expect("the first");
    let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    let _show = post(&driver, 1, "T");
    let _clear = clear(&driver);
    driver.close();
    driver.wait_for_hooks();
    std::process::exit(QUIT)
}

/// The proof that the hold of a removal at a close fits into the engine's wait: the process is gone
/// right after it, and what it did not send by then is never sent. The real half, with its own
/// times.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_app_that_clears_and_quits_leaves_nothing() {
    if is_app() {
        quit_behind_a_clear();
    }
    assert_holds_mostly(|| {
        let bus = TestBus::start();
        let portal = FakePortal::serve(&bus.address);
        portal.with(|desk| desk.number_after = SLOW);
        assert_eq!(run_app(QUITTING_APP, &bus.address, "GNOME"), Some(QUIT));
        // The bus passed on all that the app sent once the app left it, and the portal reads its
        // calls in order.
        let peer = Peer::join(&bus);
        let callers = portal.with(|desk| desk.callers.clone());
        assert_eq!(peer.count_left(&callers), 0);
        portal.wait_for_calls_before(&peer);
        assert_eq!(portal.with(|desk| desk.added.len()), 1, "it was posted");
        (portal.titles().is_empty(), removal_ages(&portal))
    });
}

/// How old the post of notification 1 was at each of its removals.
fn removal_ages(portal: &FakePortal) -> Vec<Duration> {
    portal.with(|desk| {
        let posted_at = desk.added[0].at;
        let removed = desk.removed.iter().filter(|got| got.name.ends_with("-1"));
        removed
            .map(|got| got.at.duration_since(posted_at))
            .collect()
    })
}

/// A portal of version 1 gets each post twice, the second time without the hint. That one does not
/// come behind the removal of the close.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_show_that_the_close_interrupts_is_not_posted_again() {
    let bus = TestBus::start();
    let portal = FakePortal::serve_as(&bus.address, 1, false);
    portal.with(|desk| desk.is_frozen = true);
    let surface = Arc::new(surface_on(desktop_at(&bus.address)));
    let shows = Arc::clone(&surface);
    let show = std::thread::spawn(move || {
        let (late, _ends) = late_post();
        shows.show(NotificationId::new(1), &PostedNotification::new("T"), late)
    });
    portal.wait_until("the show waits", |desk| !desk.callers.is_empty());
    surface.close();
    portal.thaw();
    let shown = show.join().expect("no panic");
    assert_eq!(shown, Err(SurfaceError::Failed));
    assert_eq!(portal.with(|desk| desk.added.len()), 1);
    assert!(portal.titles().is_empty());
}

/// The host hands such a clear over at the close, with no call.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_that_waits_for_a_stuck_show_is_made_at_the_close() {
    let (_bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    portal.with(|desk| desk.adding = Adding::Held);
    let _stuck = show(&driver, 2, "stuck");
    portal.wait_until("it takes the one thread", |desk| desk.added.len() == 2);
    let _clear = clear(&driver);
    driver.close();
    portal.wait_until("the close removes it", |desk| desk.count_of(1) == 0);
}

/// A clear that waits for the age of a post does not make the close wait as long.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_cuts_the_hold_of_a_clear_short() {
    assert_holds_mostly(|| {
        let (_bus, portal, driver) = served();
        let _show = post(&driver, 1, "T");
        let _clear = clear(&driver);
        portal.wait_until("the clear holds the last removal", |desk| {
            desk.removed.len() == 23
        });
        driver.close();
        driver.wait_for_hooks();
        portal.wait_until("the close removes it", |desk| desk.count_of(1) == 0);
        let ages = removal_ages(&portal);
        assert!(
            ages[0] >= Duration::from_millis(200),
            "never sooner: {ages:?}"
        );
        // Without the close it is half a second.
        (ages[0] < Duration::from_millis(300), ages)
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_does_not_wait_for_a_portal_that_does_not_read() {
    assert_holds_mostly(|| {
        let (bus, portal, driver) = served();
        let _show = post(&driver, 1, "T");
        portal.with(|desk| desk.is_frozen = true);
        let _clear = clear(&driver);
        let begun = Instant::now();
        driver.close();
        driver.wait_for_hooks();
        let took = begun.elapsed();
        // The bound ends the calls, and with them their connections.
        let peer = Peer::join(&bus);
        let is_left = || {
            let callers = portal.with(|desk| desk.callers.clone());
            peer.count_left(&callers) > 0
        };
        while is_left() {
            assert!(begun.elapsed() < LONG, "a connection stays");
        }
        // The engine's 250 ms, and what a machine adds.
        (took < Duration::from_millis(350), took)
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_show_posts_nothing_once_the_half_closes() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface_on(desktop_at(&bus.address));
    surface.close();
    let (late, _ends) = late_post();
    let shown = surface.show(NotificationId::new(1), &PostedNotification::new("T"), late);
    assert_eq!(shown, Err(SurfaceError::Failed));
    assert!(portal.with(|desk| desk.added.is_empty()));
}
