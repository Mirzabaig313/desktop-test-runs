//! This Windows' own hint. Ignored by default: they read the machine's network and need Windows
//! 10 version 2004. Run them on a Windows machine with
//! `cargo test -p framebind-plugin-connectivity-desktop -- --include-ignored`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use super::*;
use crate::hint_rules::LEVEL_INTERNET_ACCESS;

/// A hang guard only.
const LONG: Duration = Duration::from_secs(10);

/// How long a held callback is given to show that something waits for it.
const HELD: Duration = Duration::from_secs(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
#[ignore = "reads this machine's own network; needs Windows 10 version 2004"]
fn the_system_gives_a_hint() {
    let hints = SystemHints::new();
    let hint = hints.hint().expect("this Windows has the hint");
    assert!((0..=5).contains(&hint.level), "level {}", hint.level);
    assert!((0..=3).contains(&hint.cost), "cost {}", hint.cost);
    if hint.level == LEVEL_INTERNET_ACCESS {
        assert!(hints.interface_type().is_some(), "a default route's type");
    }
}

#[test]
#[ignore = "registers with this machine's network; needs Windows 10 version 2004"]
fn a_stop_waits_for_the_running_callback() {
    let hints = Arc::new(SystemHints::new());
    let (entered_to, entered) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let is_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&is_done);
    let read = Arc::clone(&hints);
    // Registered on a thread of its own: Windows may make the first call inside the registration.
    let (registration_to, registration) = mpsc::channel();
    let registering = Arc::clone(&hints);
    std::thread::spawn(move || {
        let registration = registering.register_hint(Arc::new(move || {
            let _ = entered_to.send(());
            let _ = lock(&released).recv_timeout(LONG);
            assert!(read.hint().is_some(), "a callback can read the hint");
            done.store(true, Ordering::SeqCst);
        }));
        let _ = registration_to.send(registration);
    });
    entered.recv_timeout(LONG).expect("the first call comes");
    let registration = registration.recv_timeout(HELD);
    let registration = registration.expect(
        "the first call runs inside the registration: this test needs one that runs beside it",
    );
    let registration = registration.expect("this Windows registers");
    let (dropped_to, dropped) = mpsc::channel();
    std::thread::spawn(move || {
        drop(registration);
        let _ = dropped_to.send(is_done.load(Ordering::SeqCst));
    });
    // The callback is held, so a cancel that waits for it has not returned.
    assert!(dropped.recv_timeout(HELD).is_err(), "the stop waits");
    release.send(()).expect("the callback is held");
    let was_done = dropped.recv_timeout(LONG).expect("the stop returns");
    assert!(was_done, "the callback ended first");
}

#[test]
#[ignore = "registers with this machine's network; needs Windows 10 version 2004"]
fn both_registrations_are_made_and_cancelled() {
    let hints = SystemHints::new();
    let change: OnSystemChange = Arc::new(|| {});
    let routes = hints.register_routes(Arc::clone(&change));
    let hint = hints.register_hint(Arc::clone(&change));
    drop(routes.expect("this Windows registers for routes"));
    drop(hint.expect("this Windows registers for the hint"));
    assert_eq!(Arc::strong_count(&change), 1, "both contexts are freed");
}

#[test]
#[ignore = "registers with this machine's network; needs Windows 10 version 2004"]
fn a_panic_in_a_callback_stays_inside() {
    let hints = SystemHints::new();
    let (entered_to, entered) = mpsc::channel();
    let registration = hints.register_hint(Arc::new(move || {
        let _ = entered_to.send(());
        panic!("a test's panic in the callback");
    }));
    entered.recv_timeout(LONG).expect("the first call comes");
    drop(registration.expect("this Windows registers"));
    assert!(hints.hint().is_some(), "the process goes on");
}
