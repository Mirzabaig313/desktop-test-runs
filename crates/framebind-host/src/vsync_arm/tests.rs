use crate::testing::heap;
use crate::vsync_arm::{MAX_DEADLINE_DELAY_MS, NextWake, VsyncArm};

const MS: i64 = 1_000_000;
const NOW: i64 = 5_000 * MS;

#[test]
fn a_wanted_frame_arms_once() {
    let mut arm = VsyncArm::new();
    assert!(!arm.is_armed());
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Vsync);
    assert!(arm.is_armed());
    // A second wanted answer while the tick is owed asks the source for nothing more.
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Unchanged);
    assert_eq!(arm.after_frame(true, None, NOW), NextWake::Unchanged);
    // The tick ends the arm; a frame that still wants one arms it again, once.
    assert!(arm.take_tick());
    assert!(!arm.is_armed());
    assert_eq!(arm.after_frame(true, None, NOW), NextWake::Vsync);
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Unchanged);
    assert!(arm.take_tick());
}

#[test]
fn a_frame_wanting_nothing_disarms() {
    let mut arm = VsyncArm::new();
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Vsync);
    // A frame drawn outside a tick (a resize) that wants nothing disarms the source.
    assert_eq!(arm.after_frame(false, None, NOW), NextWake::Nothing);
    assert!(!arm.is_armed());
    // The owed tick still comes (a frame callback cannot be taken back) and draws nothing.
    assert!(!arm.take_tick());
    // With a deadline, the frame's answer is the timer.
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Vsync);
    assert_eq!(
        arm.after_frame(false, Some(NOW + 250 * MS), NOW),
        NextWake::Deadline { delay_ms: 250 }
    );
    assert!(!arm.is_armed());
}

#[test]
fn a_reasked_tick_reuses_the_owed_one() {
    // A source whose ticks cannot be taken back (Wayland's frame callbacks): it counts the ticks
    // asked of it and sends each one once.
    let mut arm = VsyncArm::new();
    let (mut asked, mut drawn) = (0, 0);
    let ask = |asked: &mut u32, wake: NextWake| {
        if wake == NextWake::Vsync {
            *asked += 1;
        }
    };
    ask(&mut asked, arm.after_input(true, None, NOW));
    // A frame drawn outside a tick (a resize) that wants nothing: the asked tick is still owed.
    ask(&mut asked, arm.after_frame(false, None, NOW));
    assert!(!arm.is_armed());
    // A wanted answer while that tick is owed asks for no second one.
    ask(&mut asked, arm.after_input(true, None, NOW));
    // Nor does the timer's wake while a tick is owed.
    ask(&mut asked, arm.after_frame(false, Some(NOW), NOW));
    ask(&mut asked, arm.deadline_reached());
    ask(&mut asked, arm.after_input(true, None, NOW));
    assert_eq!(asked, 1);
    // The owed tick draws, and each frame that wants more asks for the next one.
    for _ in 0..3 {
        assert!(arm.take_tick());
        drawn += 1;
        ask(&mut asked, arm.after_frame(true, None, NOW));
    }
    assert!(arm.take_tick());
    drawn += 1;
    ask(&mut asked, arm.after_frame(false, None, NOW));
    // One tick asked for each tick received, and one draw per received tick: one chain.
    assert_eq!((asked, drawn), (4, 4));
    assert!(!arm.take_tick());
}

#[test]
fn an_input_wanting_nothing_leaves_it_armed() {
    let mut arm = VsyncArm::new();
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Vsync);
    // The owed frame may be for a reason the input does not report (fonts, plugin work): the
    // tick comes and the frame decides.
    assert_eq!(
        arm.after_input(false, Some(NOW + 400 * MS), NOW),
        NextWake::Unchanged
    );
    assert_eq!(arm.after_input(false, None, NOW), NextWake::Unchanged);
    assert!(arm.is_armed());
    assert!(arm.take_tick());
    // Unarmed, an input that wants nothing sets the timer for the deadline, or nothing.
    assert_eq!(
        arm.after_input(false, Some(NOW + 400 * MS), NOW),
        NextWake::Deadline { delay_ms: 400 }
    );
    assert_eq!(arm.after_input(false, None, NOW), NextWake::Nothing);
    assert!(!arm.is_armed());
}

#[test]
fn a_wanted_answer_cancels_the_deadline_timer() {
    let mut arm = VsyncArm::new();
    assert_eq!(
        arm.after_frame(false, Some(NOW + 30 * MS), NOW),
        NextWake::Deadline { delay_ms: 30 }
    );
    assert_eq!(arm.after_input(true, None, NOW), NextWake::Vsync);
    // The timer was cancelled with the arm, so a wake it sends anyway arms nothing more.
    assert_eq!(arm.deadline_reached(), NextWake::Unchanged);
    assert!(arm.take_tick());
}

#[test]
fn a_deadline_is_capped_at_sixty_seconds() {
    assert_eq!(MAX_DEADLINE_DELAY_MS, 60_000);
    let mut arm = VsyncArm::new();
    let capped = NextWake::Deadline {
        delay_ms: MAX_DEADLINE_DELAY_MS,
    };
    assert_eq!(
        arm.after_frame(false, Some(NOW + 3_600_000 * MS), NOW),
        capped
    );
    assert_eq!(arm.after_frame(false, Some(i64::MAX), NOW), capped);
    assert_eq!(arm.after_frame(false, Some(NOW + 60_000 * MS), NOW), capped);
    assert_eq!(
        arm.after_frame(false, Some(NOW + 59_999 * MS), NOW),
        NextWake::Deadline { delay_ms: 59_999 }
    );
    // A wait is rounded up to whole ms, so the wake is never before the deadline.
    assert_eq!(
        arm.after_frame(false, Some(NOW + 59_999 * MS + 1), NOW),
        capped
    );
    // A capped wake arms one tick; the frame it draws asks again for what is left.
    assert_eq!(arm.after_frame(false, Some(NOW + 90_000 * MS), NOW), capped);
    assert_eq!(arm.deadline_reached(), NextWake::Vsync);
    assert!(arm.take_tick());
    let later = NOW + 60_000 * MS;
    assert_eq!(
        arm.after_frame(false, Some(NOW + 90_000 * MS), later),
        NextWake::Deadline { delay_ms: 30_000 }
    );
}

#[test]
fn a_deadline_in_the_past_fires_once() {
    let mut arm = VsyncArm::new();
    assert_eq!(
        arm.after_frame(false, Some(NOW - 5 * MS), NOW),
        NextWake::Deadline { delay_ms: 0 }
    );
    assert_eq!(
        arm.after_frame(false, Some(i64::MIN), NOW),
        NextWake::Deadline { delay_ms: 0 }
    );
    assert_eq!(arm.deadline_reached(), NextWake::Vsync);
    // The timer is one wake: a second one arms nothing.
    assert_eq!(arm.deadline_reached(), NextWake::Unchanged);
    assert!(arm.take_tick());
    assert!(!arm.take_tick());
    // One ns ahead still waits a whole ms.
    assert_eq!(
        arm.after_frame(false, Some(NOW + 1), NOW),
        NextWake::Deadline { delay_ms: 1 }
    );
}

#[test]
fn arming_and_ticking_make_no_heap_operation() {
    let mut arm = VsyncArm::new();
    let ops = heap::ops_here(|| {
        for frame in 0..100_i64 {
            let now = NOW + frame * 16 * MS;
            std::hint::black_box(arm.after_input(frame % 3 == 0, Some(now + 8 * MS), now));
            std::hint::black_box(arm.deadline_reached());
            std::hint::black_box(arm.take_tick());
            std::hint::black_box(arm.after_frame(frame % 2 == 0, Some(now + 8 * MS), now));
        }
    });
    assert_eq!(ops, 0);
}
