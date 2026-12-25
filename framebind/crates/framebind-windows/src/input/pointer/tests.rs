//! The pointer's and the wheel's messages through the driver to an app: what a click, a right
//! click, the back button, a coalesced move and a wheel notch do, and that nothing stays open
//! however the input ends.

use framebind_host::testing::heap;
use framebind_host::vsync_arm::NextWake;

use super::super::testing::*;
use crate::messages::pointer::{
    WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
};

const MOUSE: u16 = 1;
const FINGER: u16 = 7;
const PRESSED: u16 = IN_RANGE | IN_CONTACT | FIRST;

fn click(window: &mut Window, at: (f32, f32)) {
    window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, at);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, at);
}

#[test]
fn a_click_taps_the_target() {
    let mut window = window();
    click(&mut window, ON);
    let seen = window.seen();
    assert!(seen.contains(&"tap".to_owned()), "{seen:?}");
    assert!(
        seen.contains(&"hover true".to_owned()),
        "hovers after its lift: {seen:?}"
    );
}

#[test]
fn a_right_button_reaches_secondary_click() {
    let mut window = window();
    let right = IN_RANGE | IN_CONTACT | SECOND;
    window.pointer(WM_POINTERDOWN, (MOUSE, right), PT_MOUSE, ON);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    assert!(seen.contains(&"secondary 50 50".to_owned()), "{seen:?}");
    assert!(!seen.contains(&"tap".to_owned()), "{seen:?}");
}

#[test]
fn a_right_button_while_the_left_is_held_comes_as_an_update() {
    let mut window = window();
    window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, ON);
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED | SECOND), PT_MOUSE, ON);
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED), PT_MOUSE, ON);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    // The core keeps the two apart: a button pressed during a primary press does nothing.
    assert!(
        !seen.iter().any(|line| line.starts_with("secondary")),
        "{seen:?}"
    );
    assert!(
        seen.contains(&"tap".to_owned()),
        "the primary click: {seen:?}"
    );
}

#[test]
fn the_back_button_goes_back() {
    let mut window = window();
    window.pointer(
        WM_POINTERDOWN,
        (MOUSE, IN_RANGE | IN_CONTACT | FOURTH),
        PT_MOUSE,
        ON,
    );
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    assert!(window.seen().contains(&"back".to_owned()));
}

#[test]
fn a_cancel_ends_the_other_buttons_with_no_click() {
    let mut window = window();
    let right = IN_RANGE | IN_CONTACT | SECOND;
    window.pointer(WM_POINTERDOWN, (MOUSE, right), PT_MOUSE, ON);
    window.pointer(WM_POINTERCAPTURECHANGED, (MOUSE, 0), PT_MOUSE, ON);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    assert!(
        !seen.iter().any(|line| line.starts_with("secondary")),
        "{seen:?}"
    );
}

#[test]
fn a_hover_routes_every_sample_oldest_first() {
    let mut window = window();
    let samples = [
        window.sample(PT_MOUSE, ON),
        window.sample(PT_MOUSE, BESIDE),
        window.sample(PT_MOUSE, ON),
    ];
    window.pointer_samples(WM_POINTERUPDATE, (MOUSE, IN_RANGE), &samples);
    assert_eq!(window.seen(), ["hover true", "hover false", "hover true"]);
}

#[test]
fn only_the_newest_samples_are_routed() {
    let mut window = window();
    let mut samples = vec![window.sample(PT_MOUSE, ON)];
    for _ in 0..super::MAX_POINTER_SAMPLES {
        samples.push(window.sample(PT_MOUSE, BESIDE));
    }
    window.pointer_samples(WM_POINTERUPDATE, (MOUSE, IN_RANGE), &samples);
    assert!(
        window.seen().is_empty(),
        "the oldest, on the target, is dropped"
    );
}

#[test]
fn a_press_routes_only_its_own_sample() {
    let mut window = window();
    // An older sample beside the target would be a press there, and no tap here.
    let samples = [window.sample(PT_TOUCH, BESIDE), window.sample(PT_TOUCH, ON)];
    window.pointer_samples(WM_POINTERDOWN, (FINGER, PRESSED | PRIMARY), &samples);
    window.pointer(WM_POINTERUP, (FINGER, PRIMARY), PT_TOUCH, ON);
    assert!(window.seen().contains(&"tap".to_owned()));
}

#[test]
fn a_message_with_no_sample_reaches_nothing() {
    let mut window = window();
    let none = window.pointer_samples(WM_POINTERDOWN, (MOUSE, PRESSED), &[]);
    assert_eq!(none, None);
    assert!(window.seen().is_empty());
}

#[test]
fn losing_activation_cancels_and_releases_keys() {
    let mut window = window();
    window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, ON);
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED | SECOND), PT_MOUSE, ON);
    assert_eq!(window.seen(), ["press true"]);
    let high = window.character(0x0102, 0xD83D, Default::default());
    assert!(high.is_some_and(|answer| answer.taken), "a kept half");

    let _ = window.fixture.driver.end_input();
    assert_eq!(window.seen(), ["press false"], "no tap, and nothing hovers");
    // Nothing was left open: the lift and the right release that come later do nothing.
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    assert!(
        !seen
            .iter()
            .any(|line| line == "tap" || line.starts_with("secondary")),
        "{seen:?}"
    );
    let low = window.character(0x0102, 0xDE02, Default::default());
    assert!(
        low.is_some_and(|answer| !answer.taken),
        "the half was forgotten"
    );
}

#[test]
fn ending_the_input_ends_the_hover() {
    let mut window = window();
    window.pointer(WM_POINTERUPDATE, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    assert_eq!(window.seen(), ["hover true"]);
    let _ = window.fixture.driver.end_input();
    assert_eq!(window.seen(), ["hover false"]);
}

#[test]
fn a_wheel_notch_is_one_step() {
    let mut window = window();
    let next = window.wheel_notch((50, 50));
    assert!(next.is_some());
    // Three lines of 16 dp at a scale of 1.
    assert_eq!(window.seen(), ["step 48"]);
}

#[test]
fn a_closed_window_takes_no_pointer_or_wheel() {
    let mut window = window();
    window.fixture.driver.close();
    assert_eq!(
        window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, ON),
        None
    );
    assert_eq!(window.wheel_notch((50, 50)), None);
    assert!(window.seen().is_empty());
}

#[test]
fn a_taken_press_asks_for_a_frame() {
    let mut window = window();
    let next = window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, ON);
    assert_eq!(next, Some(NextWake::Vsync));
}

#[test]
fn a_pointer_update_makes_no_heap_operation() {
    let mut window = window();
    let hover = |window: &mut Window, at| {
        window.pointer(WM_POINTERUPDATE, (MOUSE, IN_RANGE), PT_MOUSE, at);
    };
    // The first hover of each kind keeps its room.
    hover(&mut window, BESIDE);
    hover(&mut window, (510.0, 510.0));
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| hover(&mut window, (520.0, 520.0)));
    assert_eq!(ops, 0, "a hover over nothing");
}

#[test]
fn buttons_held_through_the_end_press_nothing_after() {
    let mut window = window();
    window.pointer(WM_POINTERDOWN, (MOUSE, PRESSED), PT_MOUSE, ON);
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED | SECOND), PT_MOUSE, ON);
    let _ = window.fixture.driver.end_input();
    window.seen();
    // The user still holds both buttons, then lets them go: nothing was pressed again.
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED | SECOND), PT_MOUSE, ON);
    window.pointer(WM_POINTERUPDATE, (MOUSE, PRESSED), PT_MOUSE, ON);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    let pressed = |line: &String| line == "press true" || line == "tap";
    assert!(!seen.iter().any(pressed), "{seen:?}");
    assert!(
        !seen.iter().any(|line| line.starts_with("secondary")),
        "{seen:?}"
    );
    // The next press is a press.
    click(&mut window, ON);
    assert!(window.seen().contains(&"tap".to_owned()));
}

#[test]
fn a_touch_cancel_leaves_the_mouse_buttons() {
    let mut window = window();
    let right = IN_RANGE | IN_CONTACT | SECOND;
    window.pointer(WM_POINTERDOWN, (MOUSE, right), PT_MOUSE, ON);
    window.pointer(WM_POINTERCAPTURECHANGED, (FINGER, 0), PT_TOUCH, ON);
    window.pointer(WM_POINTERUP, (MOUSE, IN_RANGE), PT_MOUSE, ON);
    let seen = window.seen();
    assert!(seen.contains(&"secondary 50 50".to_owned()), "{seen:?}");
}
