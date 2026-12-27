//! A post that its show gave up on: it is waited for, holds its id, and goes when a clear came.

use std::sync::mpsc;
use std::time::Instant;

use framebind_plugin_notifications::platform::testing::{engine_with_held_clock, late_post};
use framebind_plugin_notifications::platform::{NoticeSurface, PostedNotification, SurfaceError};

use super::fixture::LONG;
use super::*;

/// Shows notification 1 on `surface` itself, with a value that tells what became of the post.
fn show_on(surface: &PortalSurface) -> (Result<(), SurfaceError>, mpsc::Receiver<LateEnd>) {
    let (late, ends) = late_post();
    let answer = surface.show(NotificationId::new(1), &PostedNotification::new("T"), late);
    (answer.map(drop), ends)
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_late_post_after_a_clear_is_removed() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    // No time passes for the engine, so no later try of the clear removes it: the late answer does.
    let surface = surface_on(hasty_desktop_at(&bus.address));
    let driver = drive_engine(engine_with_held_clock(|_| surface));
    portal.with(|desk| {
        desk.adding = Adding::Held;
        // Sooner than the 50 ms that this half holds a removal back.
        desk.number_after = Duration::from_millis(30);
    });
    assert!(is_failed(&show(&driver, 1, "T").answer()));
    assert!(is_failed(&clear(&driver).answer()), "it may come yet");
    // The other 23 went all the same.
    let removed = take_removed(&portal);
    assert_eq!(removed.len(), 23);
    assert!(!removed.contains(&name(1)), "it would come too soon");
    portal.settle();
    assert_eq!(portal.titles(), ["T"], "it came after the clear");
    portal.wait_until("no further call is needed", |desk| desk.count_of(1) == 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_id_waits_for_its_late_post() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = hasty_driver(&bus.address);
    portal.with(|desk| desk.adding = Adding::Held);
    assert!(is_failed(&show(&driver, 1, "late").answer()));
    assert!(is_failed(&show(&driver, 1, "refused").answer()));
    assert_eq!(portal.with(|desk| desk.added.len()), 1, "it was not sent");
    portal.settle();
    // The answer is on its way to the thread that waits for it.
    let begun = Instant::now();
    while is_failed(&show(&driver, 1, "last").answer()) {
        assert!(begun.elapsed() < LONG, "it was answered");
        std::thread::yield_now();
    }
    assert_eq!(portal.titles(), ["last"]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_late_answer_is_told_once() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface_on(hasty_desktop_at(&bus.address));
    portal.with(|desk| desk.adding = Adding::Held);
    let (answer, ends) = show_on(&surface);
    assert_eq!(answer, Err(SurfaceError::Failed));
    assert!(ends.try_recv().is_err(), "it is waited for");
    portal.settle();
    assert_eq!(ends.recv_timeout(LONG), Ok(LateEnd::Landed));
    assert_eq!(ends.recv_timeout(LONG), Ok(LateEnd::Dropped));
    // One that the portal refuses late did not land.
    portal.with(|desk| {
        desk.adding = Adding::Error(TURNED_OFF);
        desk.is_frozen = true;
    });
    let (answer, ends) = show_on(&surface);
    assert_eq!(answer, Err(SurfaceError::Failed));
    portal.thaw();
    assert_eq!(ends.recv_timeout(LONG), Ok(LateEnd::Dropped));
    // A portal that left may have shown it.
    portal.with(|desk| desk.adding = Adding::Held);
    let (answer, ends) = show_on(&surface);
    assert_eq!(answer, Err(SurfaceError::Failed));
    portal.leave();
    assert_eq!(ends.recv_timeout(LONG), Ok(LateEnd::Landed));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_known_answer_drops_the_late_post() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface_on(desktop_at(&bus.address));
    for (adding, answer) in [
        (Adding::Works, Ok(())),
        (Adding::Error(TURNED_OFF), Ok(())),
        (
            Adding::Error("org.example.Error"),
            Err(SurfaceError::Failed),
        ),
    ] {
        portal.with(|desk| desk.adding = adding);
        let (answered, ends) = show_on(&surface);
        assert_eq!(answered, answer);
        assert_eq!(ends.try_recv(), Ok(LateEnd::Dropped));
    }
}

/// With its value dropped the engine would post a newer one, and the late one could replace it.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_late_post_is_waited_for_with_no_thread_too() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let mut surface = surface_on(hasty_desktop_at(&bus.address));
    surface.refuses_threads = true;
    portal.with(|desk| desk.adding = Adding::Held);
    let (done_to, done) = mpsc::channel();
    let show = std::thread::spawn(move || {
        let _ = done_to.send(show_on(&surface));
    });
    portal.wait_until("the show waits", |desk| !desk.added.is_empty());
    let early = done.recv_timeout(Duration::from_millis(u64::from(SHORT_MS) * 3));
    assert!(early.is_err(), "it does not return without its answer");
    portal.settle();
    let (answer, ends) = done.recv_timeout(LONG).expect("the answer came");
    assert_eq!(answer, Err(SurfaceError::Failed));
    assert_eq!(ends.try_recv(), Ok(LateEnd::Landed));
    show.join().expect("no panic");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_ends_the_wait() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface_on(hasty_desktop_at(&bus.address));
    portal.with(|desk| desk.adding = Adding::Held);
    let (_, ends) = show_on(&surface);
    surface.close();
    assert_eq!(ends.recv_timeout(LONG), Ok(LateEnd::Dropped));
}
