//! When the Apple shells draw a frame, read as text.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const DRIVERS: [&str; 2] = ["iOS/FrameDriver.swift", "macOS/FrameDriver.swift"];

/// What `driver` lacks to give a deadline before the link's next tick to that tick. The timer fires
/// up to 2 ms late, and an app that steps every 16 ms on a 60 Hz screen lost a frame about 2.5
/// times a second.
fn gaps(driver: &str) -> Vec<&'static str> {
    let mut gaps = Vec::new();
    let tick = squeezed(body_of(driver, "fileprivate func tick("));
    if !tick.contains("nanoseconds(ofSeconds: link.targetTimestamp)") {
        gaps.push("the tick says when the next one comes");
    }
    let frame = body_of(driver, "private func drawFrame(");
    // The app's code in the frame and the after-call step can both set a deadline.
    if !comes_before(frame, "onFrame?()", "isDue(by: nextTick)")
        || !comes_before(frame, "isPaused = true", "isDue(by: nextTick)")
    {
        gaps.push("the deadline is read last");
    }
    let due = squeezed(body_of(driver, "private func isDue("));
    if !due.contains("guard let nextTick, let deadline = session.nextDeadlineNanoseconds")
        || !due.contains("return deadline <= nextTick")
    {
        gaps.push("a deadline at the next tick is that tick's");
    }
    gaps
}

#[test]
fn a_deadline_before_the_next_tick_keeps_the_link_running() {
    for file in DRIVERS {
        assert_eq!(gaps(&code_of(file)), [""; 0], "{file}");
    }
}

#[test]
fn a_driver_that_leaves_it_to_the_timer_is_found() {
    let code = code_of(DRIVERS[1]);
    let timer_only = code.replace(" || isDue(by: nextTick)", "");
    assert_eq!(gaps(&timer_only), ["the deadline is read last"]);
}

#[test]
fn a_draw_outside_a_tick_knows_no_next_one() {
    // The link may be paused then, and nothing would come.
    for file in DRIVERS {
        let now = squeezed(body_of(&code_of(file), "func drawNow("));
        assert!(!now.contains("nextTick"), "{file}");
    }
}

/// A subclass sizes the window after `super.applicationDidFinishLaunching`. A frame before that
/// would leave a drawable of a size that no later frame uses.
#[test]
fn the_mac_draws_its_first_frame_after_the_launch() {
    let app = code_of("macOS/HostApp.swift");
    let launch = squeezed(body_of(&app, "func applicationDidFinishLaunching("));
    let (_, later) = launch
        .split_once("DispatchQueue.main.async {")
        .expect("something waits for the launch to end");
    assert!(comes_before(later, "launchEnded = true", "reportLayout()"));
    let layout = body_of(&app, "private func layout(");
    let guard = "guard launchEnded, widthPixels > 0, heightPixels > 0 else { return }";
    assert!(comes_before(layout, guard, "session.attach("));
}
