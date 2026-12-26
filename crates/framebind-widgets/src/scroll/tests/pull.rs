//! A pull past the start of a view with a refresh, in the physics alone: the content stays, the
//! finger's way past the start is the pull, and nothing but a drag has one.

use framebind_core::FlingConfig;

use super::super::physics::{Motion, Scroll};

/// A view of 800 dp over 2,000 dp of content at `offset`, whose drags at the start are pulls.
fn pulling(offset: f32) -> Scroll {
    let mut s = Scroll::new(offset);
    s.hold_pulls();
    s.set_sizes(800.0, 2_000.0);
    s
}

#[test]
fn pull_at_top_keeps_content_still() {
    let mut s = pulling(0.0);
    s.drag_start(10.0);
    s.drag_to(110.0);
    assert_eq!((s.offset, s.pull()), (0.0, 100.0));
    s.drag_to(1_010.0);
    assert_eq!((s.offset, s.pull()), (0.0, 1_000.0), "however far");
}

#[test]
fn drag_back_up_returns_pull_first() {
    let mut s = pulling(0.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    s.drag_to(40.0);
    assert_eq!((s.offset, s.pull()), (0.0, 40.0), "the pull goes back");
    s.drag_to(0.0);
    assert_eq!((s.offset, s.pull()), (0.0, 0.0));
    s.drag_to(-30.0);
    assert_eq!((s.offset, s.pull()), (30.0, 0.0), "then it scrolls");
}

#[test]
fn pull_away_from_top_scrolls_normally() {
    let mut s = pulling(300.0);
    s.drag_start(0.0);
    s.drag_to(200.0);
    assert_eq!((s.offset, s.pull()), (100.0, 0.0));
    s.drag_to(350.0);
    assert_eq!((s.offset, s.pull()), (0.0, 50.0), "the rest is a pull");
}

#[test]
fn no_refresh_keeps_the_top_bounce() {
    let mut s = Scroll::new(0.0);
    s.set_sizes(800.0, 2_000.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    assert!(s.offset < 0.0, "stretched: {}", s.offset);
    assert_eq!(s.pull(), 0.0);
    assert!(s.release(0.0));
    assert!(matches!(s.motion, Motion::Settling { .. }));
}

#[test]
fn a_released_pull_flings_only_upwards() {
    // The finger still goes down: the release ends there.
    let mut s = pulling(0.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    assert!(!s.release(3_000.0));
    assert_eq!((s.motion, s.offset, s.pull()), (Motion::Idle, 0.0, 0.0));
    // It goes up: the content flings on.
    let mut s = pulling(0.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    assert!(s.release(-3_000.0));
    assert!(s.step(16.0) && s.offset > 0.0);
    assert_eq!(s.pull(), 0.0, "a fling has no pull");
}

#[test]
fn a_caught_bounce_pulls_from_where_it_shows() {
    let mut s = pulling(0.0);
    s.offset = -30.0;
    s.drag_start(0.0);
    s.drag_to(50.0);
    assert_eq!((s.offset, s.pull()), (-30.0, 50.0), "held where it shows");
    s.drag_to(-20.0);
    assert_eq!((s.offset, s.pull()), (-10.0, 0.0), "1:1 to the start");
    s.drag_to(-40.0);
    assert_eq!((s.offset, s.pull()), (10.0, 0.0));
}

#[test]
fn new_sizes_keep_the_pull() {
    let mut s = pulling(0.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    s.set_sizes(800.0, 3_000.0);
    assert_eq!((s.offset, s.pull()), (0.0, 100.0));
    s.drag_to(120.0);
    assert_eq!((s.offset, s.pull()), (0.0, 120.0));
    s.drag_to(-20.0);
    assert_eq!((s.offset, s.pull()), (20.0, 0.0));
}

#[test]
fn a_jump_or_a_step_leaves_no_pull() {
    let mut s = pulling(0.0);
    s.drag_start(0.0);
    s.drag_to(100.0);
    s.jump(500.0);
    assert_eq!(s.pull(), 0.0);
    s.drag_to(200.0);
    assert_eq!((s.offset, s.pull()), (500.0, 0.0), "the drag is over");
    s.jump(0.0);
    assert!(!s.wheel_step(120.0), "a step at the top moves nothing");
    assert_eq!((s.offset, s.pull()), (0.0, 0.0));
}

#[test]
fn a_trackpad_pull_begins_on_short_content() {
    let mut s = Scroll::new(0.0);
    s.hold_pulls();
    assert!(!s.takes_begin(5.0), "no sizes known");
    s.set_sizes(800.0, 100.0);
    assert!(s.takes_begin(5.0), "down is a pull");
    assert!(s.takes_begin(0.0));
    assert!(!s.takes_begin(-5.0), "up is the view around's");
    // Away from the top it is taken as any view takes it.
    let mut s = pulling(1_200.0);
    assert!(!s.takes_begin(-5.0) && s.takes_begin(5.0));
    s.release_with(0.0, FlingConfig::default(), &mut |_| false);
    assert_eq!(s.pull(), 0.0);
}
