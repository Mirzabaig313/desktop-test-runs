use std::io::ErrorKind;

use framebind_host::vsync_arm::{MAX_DEADLINE_DELAY_MS, NextWake};

use super::{DeadlineTimer, SocketStep, TimerSetting};

#[test]
fn a_blocked_flush_is_not_a_failure() {
    assert_eq!(SocketStep::of(Ok(())), SocketStep::Done);
    assert_eq!(
        SocketStep::of(Err(Some(ErrorKind::WouldBlock))),
        SocketStep::WouldBlock
    );
}

#[test]
fn every_other_socket_error_is_a_failure() {
    for kind in [ErrorKind::BrokenPipe, ErrorKind::ConnectionReset] {
        assert_eq!(SocketStep::of(Err(Some(kind))), SocketStep::Failed);
    }
    assert_eq!(SocketStep::of(Err(None)), SocketStep::Failed);
}

#[test]
fn a_deadline_now_still_arms_the_timer() {
    assert_eq!(
        TimerSetting::of(NextWake::Deadline { delay_ms: 0 }),
        TimerSetting::Fire { secs: 0, nanos: 1 },
        "a zero timerfd value would disarm it"
    );
}

#[test]
fn a_deadline_sets_seconds_and_nanoseconds() {
    assert_eq!(
        TimerSetting::of(NextWake::Deadline { delay_ms: 1_250 }),
        TimerSetting::Fire {
            secs: 1,
            nanos: 250_000_000
        }
    );
    assert_eq!(
        TimerSetting::of(NextWake::Deadline {
            delay_ms: MAX_DEADLINE_DELAY_MS
        }),
        TimerSetting::Fire { secs: 60, nanos: 0 }
    );
}

#[test]
fn a_tick_or_rest_cancels_the_timer() {
    assert_eq!(TimerSetting::of(NextWake::Vsync), TimerSetting::Cancel);
    assert_eq!(TimerSetting::of(NextWake::Nothing), TimerSetting::Cancel);
    assert_eq!(TimerSetting::of(NextWake::Unchanged), TimerSetting::Keep);
}

// The descriptors themselves, on Linux: what `poll` reports after a wake, a timer and a
// cancel. Each wait has something ready, so none blocks.

/// A descriptor that is never readable, in the display's place.
#[cfg(target_os = "linux")]
fn quiet_display() -> std::os::fd::OwnedFd {
    use rustix::event::{EventfdFlags, eventfd};

    eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).expect("an eventfd")
}

#[cfg(target_os = "linux")]
#[test]
fn a_wake_signal_makes_the_loop_ready() {
    let descriptors = super::Descriptors::new(false).expect("the descriptors");
    let display = quiet_display();
    (descriptors.wake_signal())();
    let ready = descriptors
        .wait(std::os::fd::AsFd::as_fd(&display), false)
        .expect("poll");
    assert!(ready.wake && !ready.timer && !ready.display && !ready.check);
}

#[cfg(target_os = "linux")]
#[test]
fn a_drained_wake_is_no_longer_ready() {
    let descriptors = super::Descriptors::new(false).expect("the descriptors");
    let display = quiet_display();
    (descriptors.wake_signal())();
    descriptors.drain_wake();
    descriptors
        .set_timer(TimerSetting::Fire { secs: 0, nanos: 1 })
        .expect("the timer is set");
    let ready = descriptors
        .wait(std::os::fd::AsFd::as_fd(&display), false)
        .expect("poll");
    assert!(ready.timer, "the timer fired");
    assert!(!ready.wake, "the drained wake");
}

#[cfg(target_os = "linux")]
#[test]
fn a_cancelled_timer_never_fires() {
    let descriptors = super::Descriptors::new(true).expect("the descriptors");
    let display = quiet_display();
    descriptors
        .set_timer(TimerSetting::Fire { secs: 0, nanos: 1 })
        .expect("the timer is set");
    descriptors
        .set_timer(TimerSetting::Cancel)
        .expect("the timer is cancelled");
    descriptors
        .set_check_timer(0)
        .expect("the check timer is set");
    let ready = descriptors
        .wait(std::os::fd::AsFd::as_fd(&display), false)
        .expect("poll");
    assert!(ready.check, "the check timer fired");
    assert!(!ready.timer, "the cancelled timer");
}

#[cfg(target_os = "linux")]
#[test]
fn a_blocked_flush_waits_for_room() {
    let descriptors = super::Descriptors::new(false).expect("the descriptors");
    // An `eventfd` has room for a write and nothing to read: without the wait for room this
    // poll would not return.
    let display = quiet_display();
    let ready = descriptors
        .wait(std::os::fd::AsFd::as_fd(&display), true)
        .expect("poll");
    assert!(!ready.display, "room is nothing to read");
    assert!(!ready.wake && !ready.timer && !ready.check);
}

#[test]
fn a_timer_that_is_not_set_is_not_cancelled() {
    let mut timer = DeadlineTimer::default();
    let fires = TimerSetting::Fire {
        secs: 0,
        nanos: 5_000_000,
    };
    let deadline = NextWake::Deadline { delay_ms: 5 };
    assert_eq!(timer.follow(NextWake::Nothing), TimerSetting::Keep);
    assert_eq!(timer.follow(deadline), fires);
    assert_eq!(timer.follow(NextWake::Unchanged), TimerSetting::Keep);
    assert_eq!(timer.follow(deadline), fires, "a new wait replaces it");
    assert_eq!(timer.follow(NextWake::Vsync), TimerSetting::Cancel);
    assert_eq!(timer.follow(NextWake::Nothing), TimerSetting::Keep, "once");
    timer.follow(deadline);
    timer.fired();
    assert_eq!(timer.follow(NextWake::Nothing), TimerSetting::Keep);
}
