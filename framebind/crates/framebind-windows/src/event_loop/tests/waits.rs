//! The handles on a real Windows. [`HANG_GUARD`] ends a wait that nothing else ends.

use std::sync::Arc;

use crate::event_loop::waits::{Waits, now_ns};
use crate::event_loop::{Ready, TimerSetting};
use crate::wake::WakeLatch;

/// 10 s.
const HANG_GUARD: TimerSetting = TimerSetting::Fire {
    due_100ns: -100_000_000,
};
const NOW: TimerSetting = TimerSetting::Fire { due_100ns: -1 };

fn waits() -> Waits {
    Waits::new().unwrap_or_else(|| panic!("no event or no timer"))
}

/// The next wait that the event or the timer ended. A message can end one too.
fn next(waits: &Waits) -> Ready {
    for _ in 0..100 {
        let ready = waits.wait().unwrap_or_else(|| panic!("the wait failed"));
        if ready != Ready::default() {
            return ready;
        }
        waits.run_messages();
    }
    panic!("100 waits ended for messages");
}

#[test]
fn a_wake_from_another_thread_ends_the_wait() {
    let waits = waits();
    assert!(waits.set_timer(HANG_GUARD));
    let latch = Arc::new(WakeLatch::new(waits.wake_signal()));
    let hook = Arc::clone(&latch);
    let waking = std::thread::spawn(move || {
        for _ in 0..3 {
            hook.wake();
        }
    });
    waking
        .join()
        .unwrap_or_else(|_| panic!("the waking thread"));
    assert!(next(&waits).wake, "the timer ended the wait");
    assert!(latch.take(), "one delivery is owed");
    // Three wakes made one signal, and the wait took it.
    assert!(waits.set_timer(NOW));
    let after = next(&waits);
    assert!(after.timer && !after.wake, "{after:?}");
}

#[test]
fn a_wake_during_the_wait_ends_it() {
    // The wake comes before the wait or during it.
    let waits = waits();
    assert!(waits.set_timer(HANG_GUARD));
    let signal = waits.wake_signal();
    let waking = std::thread::spawn(move || {
        std::thread::yield_now();
        signal();
    });
    assert!(next(&waits).wake, "the timer ended the wait");
    waking
        .join()
        .unwrap_or_else(|_| panic!("the waking thread"));
}

#[test]
fn the_timer_fires_after_its_time() {
    let waits = waits();
    let start = now_ns();
    assert!(waits.set_timer(TimerSetting::Fire {
        due_100ns: -200_000
    }));
    assert!(next(&waits).timer);
    let waited_ns = now_ns() - start;
    // Windows may round the wait down by a fraction of a millisecond.
    assert!(waited_ns >= 19_000_000, "{waited_ns} ns");
}

#[test]
fn a_cancelled_timer_never_fires() {
    let waits = waits();
    // The timer has fired already, so the cancel has to take its signal.
    assert!(waits.set_timer(NOW));
    std::thread::yield_now();
    assert!(waits.set_timer(TimerSetting::Cancel));
    (waits.wake_signal())();
    let ready = next(&waits);
    assert!(ready.wake && !ready.timer, "{ready:?}");
}

#[test]
fn the_frame_clock_never_goes_back() {
    let times: Vec<i64> = (0..1_000).map(|_| now_ns()).collect();
    assert!(times[0] > 0, "{}", times[0]);
    assert!(times.is_sorted());
}
