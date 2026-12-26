//! What the loop makes of a wait's answer and of the app's next wake, and on Windows the wait
//! itself (`waits`).

use framebind_host::vsync_arm::{MAX_DEADLINE_DELAY_MS, NextWake, VsyncArm};

use super::{MemoryWatch, Ready, TimerSetting, Woken};

#[cfg(target_os = "windows")]
mod waits;

#[test]
fn a_deadline_now_still_fires() {
    // A due time of 0 is a date, not a wait: it has to be below 0.
    let now = TimerSetting::of(NextWake::Deadline { delay_ms: 0 });
    assert_eq!(now, TimerSetting::Fire { due_100ns: -1 });
}

#[test]
fn a_deadline_is_a_wait_from_now() {
    let after = |delay_ms| TimerSetting::of(NextWake::Deadline { delay_ms });
    assert_eq!(after(1), TimerSetting::Fire { due_100ns: -10_000 });
    let longest = TimerSetting::Fire {
        due_100ns: -600_000_000,
    };
    assert_eq!(after(MAX_DEADLINE_DELAY_MS), longest);
}

#[test]
fn a_tick_or_rest_cancels_the_timer() {
    assert_eq!(TimerSetting::of(NextWake::Vsync), TimerSetting::Cancel);
    assert_eq!(TimerSetting::of(NextWake::Nothing), TimerSetting::Cancel);
    assert_eq!(TimerSetting::of(NextWake::Unchanged), TimerSetting::Keep);
}

#[test]
fn an_app_at_rest_leaves_no_timer() {
    let mut arm = VsyncArm::new();
    let timer = TimerSetting::of(arm.after_input(false, Some(5_000_000), 0));
    assert_eq!(timer, TimerSetting::Fire { due_100ns: -50_000 });
    assert_eq!(
        TimerSetting::of(arm.deadline_reached()),
        TimerSetting::Cancel,
        "the tick replaces the timer"
    );
    assert!(arm.take_tick());
    let rest = TimerSetting::of(arm.after_frame(false, None, 6_000_000));
    assert_eq!(rest, TimerSetting::Cancel, "nothing is left to wake for");
}

#[test]
fn each_answer_of_the_wait_is_read() {
    assert_eq!(Woken::of(0), Woken::Wake);
    assert_eq!(Woken::of(1), Woken::Timer);
    assert_eq!(Woken::of(2), Woken::Memory);
    assert_eq!(Woken::of(3), Woken::Messages);
    // Past the handles, abandoned, an I/O completion, a timeout and a failure.
    for other in [4, 0x80, 0x81, 0xC0, 0x102, u32::MAX] {
        assert_eq!(Woken::of(other), Woken::Failed, "{other:#x}");
    }
}

#[test]
fn a_wake_never_hides_a_fired_timer() {
    // The wait names the first handle only, so the second is looked at after it.
    let both = Ready {
        wake: true,
        timer: true,
        low_memory: false,
    };
    assert_eq!(Ready::of(Woken::Wake, || true), Some(both));
    let wake = Ready {
        wake: true,
        timer: false,
        low_memory: false,
    };
    assert_eq!(Ready::of(Woken::Wake, || false), Some(wake));
}

#[test]
fn only_a_wake_looks_at_the_timer_again() {
    let unread = || -> bool { panic!("the wait has said it") };
    let timer = Ready {
        wake: false,
        timer: true,
        low_memory: false,
    };
    assert_eq!(Ready::of(Woken::Timer, unread), Some(timer));
    assert_eq!(Ready::of(Woken::Messages, unread), Some(Ready::default()));
    assert_eq!(Ready::of(Woken::Memory, unread), Some(Ready::default()));
    assert_eq!(Ready::of(Woken::Failed, unread), None);
}

#[test]
fn low_memory_is_told_once_until_memory_is_plentiful_again() {
    let start = MemoryWatch::default();
    assert_eq!(start, MemoryWatch::Low);
    let (watch, told) = start.fired();
    assert_eq!((watch, told), (MemoryWatch::High, true), "told once");
    let (watch, told) = watch.fired();
    assert_eq!(
        (watch, told),
        (MemoryWatch::Low, false),
        "plentiful again: nothing told"
    );
    assert_eq!(
        watch.fired(),
        (MemoryWatch::High, true),
        "low again: told again"
    );
}
