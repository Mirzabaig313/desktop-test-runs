//! The seat's input through the driver to an app: what a click, a right click, a wheel notch, a
//! touchpad and a finger do, and that nothing stays open however it ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Axis, AxisScroll, BackEvent, BuildCx, Dimension, ElementId, FlingConfig, FlingCurve,
    LayoutStyle, Offsets, PanPhase, Position, Rgba, Signal, Visual, signal,
};
use framebind_host::AppConfig;
use framebind_host::testing::heap;

use super::*;
use crate::test_support::{Fixture, fixture_of, gallery};
use crate::wayland::cursor::{SHAPE_DEFAULT, SHAPE_TEXT};
use framebind_host::driver::guard_dispatch;
use framebind_host::driver::testing::{FRAME_NS, suspended};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_SIDE: u32 = 0x113;
const RELEASED: u32 = 0;
const PRESSED: u32 = 1;
const VERTICAL: u32 = 0;
const FINGER: PointerSignal = PointerSignal::AxisSource(1);

/// After every settling frame.
const T: i64 = FRAME_NS * 300;

/// On the target of [`window`], and beside it.
const ON: (f64, f64) = (50.0, 50.0);
const BESIDE: (f64, f64) = (500.0, 500.0);

/// A seat with a pointer, a keyboard and a touch screen.
const BOTH: Devices = Devices {
    pointer: true,
    keyboard: true,
    touch: true,
};

type Seen = Rc<RefCell<Vec<String>>>;

/// A window whose app writes down what its target, a box of 100 dp, gets.
struct Window {
    fixture: Fixture,
    seen: Seen,
    now_ns: i64,
}

fn target(cx: &mut BuildCx, seen: &Seen) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(100.0),
        ..LayoutStyle::default()
    });
    let pressed = signal(false);
    cx.bind_visual(e, move || {
        let level = if pressed.get() { 200 } else { 10 };
        Visual::default().background(Rgba(level, 10, 10, 255))
    });
    cx.set_cursor(e, framebind_core::Cursor::Text);
    let note = |seen: &Seen| {
        let seen = Rc::clone(seen);
        move |line: String| seen.borrow_mut().push(line)
    };
    let tapped = note(seen);
    cx.on_tap(e, move || tapped("tap".into()));
    let press = note(seen);
    cx.on_press_change(e, move |down| {
        pressed.set(down);
        press(format!("press {down}"));
    });
    let hover = note(seen);
    cx.on_hover_change(e, move |inside| hover(format!("hover {inside}")));
    let secondary = note(seen);
    cx.on_secondary_click_at(e, move |x, y| secondary(format!("secondary {x} {y}")));
    let scroll = note(seen);
    cx.on_scroll_input(e, Axis::Vertical, move |input| {
        scroll(match input {
            AxisScroll::Step { delta_dp } => format!("step {delta_dp}"),
            AxisScroll::Begin { .. } => "begin".into(),
            AxisScroll::Update { delta_dp } => format!("update {delta_dp}"),
            AxisScroll::End { velocity_dp } => format!("end {velocity_dp}"),
            _ => "other".into(),
        });
        true
    });
    e
}

fn window() -> Window {
    let seen = Seen::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let seen = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Percent(100.0),
                height: Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            let item = target(cx, &seen);
            let back = Rc::clone(&seen);
            let enabled = signal(true);
            cx.on_back(item, enabled, move |event| {
                assert_eq!(event, BackEvent::Invoked);
                back.borrow_mut().push("back".into());
                true
            });
            cx.set_children(root, &[item]);
            root
        }
    });
    let mut fixture = fixture_of(config);
    fixture.driver.devices(BOTH, T);
    Window {
        fixture,
        seen,
        now_ns: T,
    }
}

impl Window {
    /// Sends `signals` as one read, 10 ms after what was sent before; the last answer.
    fn pointer(&mut self, signals: &[PointerSignal]) -> Option<NextWake> {
        self.now_ns += 10_000_000;
        let mut next = None;
        for signal in signals {
            next = self.fixture.driver.pointer(*signal, self.now_ns).or(next);
        }
        self.fixture.driver.settle_hover(self.now_ns).or(next)
    }

    fn touch(&mut self, signals: &[TouchSignal]) -> Option<NextWake> {
        self.now_ns += 10_000_000;
        let mut next = None;
        for signal in signals {
            next = self.fixture.driver.touch(*signal, self.now_ns).or(next);
        }
        next
    }

    /// An event's time, which follows the frame clock.
    fn ms(&self) -> u32 {
        u32::try_from(self.now_ns / 1_000_000).expect("a small time") + 10
    }

    fn enter(&mut self, (x, y): (f64, f64)) {
        self.pointer(&[
            PointerSignal::Enter { serial: 3, x, y },
            PointerSignal::Frame,
        ]);
    }

    fn button(&mut self, button: u32, state: u32) -> Option<NextWake> {
        let time_ms = self.ms();
        self.pointer(&[
            PointerSignal::Button {
                time_ms,
                button,
                state,
            },
            PointerSignal::Frame,
        ])
    }

    fn finger(&mut self, value: f64) {
        let time_ms = self.ms();
        self.pointer(&[
            FINGER,
            PointerSignal::Axis {
                time_ms,
                axis: VERTICAL,
                value,
            },
            PointerSignal::Frame,
        ]);
    }

    fn touch_down(&mut self, id: i32, (x, y): (f64, f64)) {
        let time_ms = self.ms();
        self.touch(&[TouchSignal::Down { time_ms, id, x, y }, TouchSignal::Frame]);
    }

    fn touch_up(&mut self, id: i32) {
        let time_ms = self.ms();
        self.touch(&[TouchSignal::Up { time_ms, id }, TouchSignal::Frame]);
    }

    /// What the target got since the last call.
    fn seen(&self) -> Vec<String> {
        self.seen.borrow_mut().drain(..).collect()
    }
}

/// A window with the left button down on the target.
fn pressed() -> Window {
    let mut window = window();
    window.enter(ON);
    window.button(BTN_LEFT, PRESSED);
    assert_eq!(window.seen(), ["hover true", "press true"]);
    window
}

/// A window with a finger's scroll open on the target.
fn scrolling() -> Window {
    let mut window = window();
    window.enter(ON);
    window.finger(4.0);
    window.finger(4.0);
    assert_eq!(
        window.seen(),
        ["hover true", "begin", "update -4", "update -4"]
    );
    window
}

/// A window with a finger down on the target.
fn touched() -> Window {
    let mut window = window();
    window.touch_down(5, ON);
    assert_eq!(window.seen(), ["press true"]);
    window
}

/// The pointer comes back and clicks, then a finger taps: all of it reaches the target. The
/// right click comes first: a press left open in the app would block it, where a left press ends
/// that one by itself.
fn still_takes_input(window: &mut Window) {
    window.fixture.driver.devices(BOTH, window.now_ns);
    window.enter(ON);
    window.button(BTN_RIGHT, PRESSED);
    window.button(BTN_RIGHT, RELEASED);
    window.button(BTN_LEFT, PRESSED);
    window.button(BTN_LEFT, RELEASED);
    window.touch_down(9, ON);
    window.touch_up(9);
    assert_eq!(
        window.seen(),
        [
            "hover true",
            "secondary 50 50",
            "press true",
            "press false",
            "tap",
            "hover false",
            "press true",
            "press false",
            "tap"
        ]
    );
}

fn suspend(window: &mut Window) {
    let now_ns = window.now_ns;
    assert_eq!(
        window.fixture.configure(suspended(true), now_ns),
        NextWake::Nothing
    );
}

fn show(window: &mut Window) {
    let now_ns = window.now_ns;
    window.fixture.configure(suspended(false), now_ns);
}

fn offer(window: &mut Window, pointer: bool, touch: bool) {
    let now_ns = window.now_ns;
    let offered = Devices {
        pointer,
        touch,
        ..BOTH
    };
    window.fixture.driver.devices(offered, now_ns);
}

#[test]
fn a_click_taps_and_asks_for_a_frame() {
    let mut window = window();
    window.enter(ON);
    assert_eq!(
        window.button(BTN_LEFT, PRESSED),
        Some(NextWake::Vsync),
        "the press shows"
    );
    window.button(BTN_LEFT, RELEASED);
    assert_eq!(
        window.seen(),
        ["hover true", "press true", "press false", "tap"]
    );
}

#[test]
fn a_right_button_reaches_secondary_click() {
    let mut window = window();
    window.enter(ON);
    window.button(BTN_RIGHT, PRESSED);
    assert_eq!(
        window.seen(),
        ["hover true", "secondary 50 50"],
        "a menu opens at the press"
    );
    window.button(BTN_RIGHT, RELEASED);
    assert_eq!(window.seen(), [""; 0]);
}

#[test]
fn the_back_button_goes_back() {
    let mut window = window();
    window.enter(BESIDE);
    window.button(BTN_SIDE, PRESSED);
    window.button(BTN_SIDE, RELEASED);
    assert_eq!(window.seen(), ["back"]);
}

#[test]
fn a_wheel_notch_scrolls_three_lines() {
    let mut window = window();
    window.enter(ON);
    window.pointer(&[
        PointerSignal::AxisSource(0),
        PointerSignal::AxisValue120 {
            axis: VERTICAL,
            value120: -120,
        },
        PointerSignal::Frame,
    ]);
    assert_eq!(window.seen(), ["hover true", "step 48"]);
}

#[test]
fn a_lifted_finger_flings() {
    let mut window = scrolling();
    let time_ms = window.ms();
    window.pointer(&[
        FINGER,
        PointerSignal::AxisStop {
            time_ms,
            axis: VERTICAL,
        },
        PointerSignal::Frame,
    ]);
    assert_eq!(window.seen(), ["end -400"], "4 dp every 10 ms");
}

#[test]
fn a_touch_ends_the_hover() {
    let mut window = window();
    window.enter(ON);
    window.touch_down(5, BESIDE);
    assert_eq!(window.seen(), ["hover true", "hover false"]);
}

#[test]
fn a_touch_comes_after_a_waiting_hover() {
    let mut window = window();
    let (x, y) = ON;
    for signal in [
        PointerSignal::Enter { serial: 3, x, y },
        PointerSignal::Frame,
    ] {
        window.fixture.driver.pointer(signal, T);
    }
    window.touch_down(5, BESIDE);
    window.fixture.driver.settle_hover(T);
    assert_eq!(
        window.seen(),
        ["hover true", "hover false"],
        "nothing stays hovered under a finger"
    );
}

#[test]
fn a_leave_ends_the_press() {
    let mut window = pressed();
    window.pointer(&[PointerSignal::Leave]);
    assert_eq!(window.seen(), ["press false", "hover false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_leave_ends_the_scroll() {
    let mut window = scrolling();
    window.pointer(&[PointerSignal::Leave]);
    assert_eq!(window.seen(), ["end 0", "hover false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_suspended_window_ends_its_press() {
    let mut window = pressed();
    suspend(&mut window);
    assert_eq!(window.seen(), ["press false", "hover false"]);
    show(&mut window);
    window.button(BTN_LEFT, RELEASED);
    assert_eq!(window.seen(), [""; 0], "the old release goes nowhere");
    still_takes_input(&mut window);
}

#[test]
fn a_suspended_window_ends_its_scroll() {
    let mut window = scrolling();
    suspend(&mut window);
    assert_eq!(window.seen(), ["end 0", "hover false"]);
    show(&mut window);
    still_takes_input(&mut window);
}

#[test]
fn a_suspended_window_ends_its_touches() {
    let mut window = touched();
    suspend(&mut window);
    assert_eq!(window.seen(), ["press false"]);
    show(&mut window);
    window.touch_up(5);
    assert_eq!(window.seen(), [""; 0]);
    still_takes_input(&mut window);
}

#[test]
fn a_close_ends_what_is_open() {
    for (mut window, ended) in [
        (pressed(), vec!["press false", "hover false"]),
        (scrolling(), vec!["end 0", "hover false"]),
        (touched(), vec!["press false"]),
    ] {
        window.fixture.driver.finish(0);
        assert_eq!(window.seen(), ended);
        window.button(BTN_LEFT, PRESSED);
        window.touch_down(6, ON);
        window.fixture.driver.devices(Devices::default(), T);
        window.fixture.driver.finish(0);
        assert_eq!(window.seen(), [""; 0], "a closed window takes no input");
    }
}

#[test]
fn a_panic_calls_the_app_no_more() {
    let mut window = pressed();
    guard_dispatch(&mut window.fixture.driver, |_| panic!("a handler panics"));
    assert_eq!(window.seen(), [""; 0], "its state is not trusted");
    assert_eq!(window.button(BTN_LEFT, RELEASED), None);
}

#[test]
fn a_lost_pointer_ends_its_press() {
    let mut window = pressed();
    offer(&mut window, false, true);
    assert_eq!(window.seen(), ["press false", "hover false"]);
    window.button(BTN_LEFT, RELEASED);
    assert_eq!(window.seen(), [""; 0]);
    still_takes_input(&mut window);
}

#[test]
fn a_lost_pointer_ends_its_scroll() {
    let mut window = scrolling();
    offer(&mut window, false, true);
    assert_eq!(window.seen(), ["end 0", "hover false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_lost_touch_screen_ends_its_touches() {
    let mut window = touched();
    offer(&mut window, true, false);
    assert_eq!(window.seen(), ["press false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_seat_that_goes_ends_everything() {
    let mut window = scrolling();
    window.touch_down(5, BESIDE);
    window.button(BTN_RIGHT, PRESSED);
    window.seen();
    offer(&mut window, false, false);
    assert_eq!(window.seen(), ["end 0"], "the touch ended the hover");
    still_takes_input(&mut window);
}

#[test]
fn a_device_that_stays_keeps_its_press() {
    let mut window = pressed();
    offer(&mut window, true, false);
    window.button(BTN_LEFT, RELEASED);
    assert_eq!(window.seen(), ["press false", "tap"]);
}

#[test]
fn a_touch_cancel_ends_its_touches() {
    let mut window = touched();
    window.touch_down(6, BESIDE);
    window.touch(&[TouchSignal::Cancel]);
    assert_eq!(window.seen(), ["press false"]);
    still_takes_input(&mut window);
}

#[test]
fn the_cursor_follows_the_app() {
    let mut window = window();
    let shape = |window: &mut Window| {
        let change = window.fixture.driver.cursor_change();
        change.map(|change| (change.serial, change.shape))
    };
    assert_eq!(shape(&mut window), None, "the pointer is elsewhere");
    window.enter(ON);
    assert_eq!(shape(&mut window), Some((3, SHAPE_TEXT)));
    assert_eq!(shape(&mut window), None, "it shows");
    window.pointer(&[
        PointerSignal::Motion {
            time_ms: 1,
            x: BESIDE.0,
            y: BESIDE.1,
        },
        PointerSignal::Frame,
    ]);
    assert_eq!(shape(&mut window), Some((3, SHAPE_DEFAULT)));
    window.pointer(&[PointerSignal::Leave]);
    assert_eq!(shape(&mut window), None);
}

#[test]
fn a_held_cursor_wins_over_the_apps() {
    let mut window = window();
    let held = window.fixture.driver.hold_cursor(Some(25));
    assert_eq!(held, None, "the pointer is elsewhere");
    window.enter(ON);
    let held = window.fixture.driver.hold_cursor(Some(25));
    assert_eq!(
        held.map(|change| (change.serial, change.shape)),
        Some((3, 25))
    );
    let again = window.fixture.driver.cursor_change();
    assert_eq!(again, None, "the edge's shape stays");
    let free = window.fixture.driver.hold_cursor(None);
    assert_eq!(
        free.map(|change| change.shape),
        Some(SHAPE_TEXT),
        "the app's again"
    );
}

#[test]
fn pointer_motion_makes_no_heap_operation() {
    let mut fixture = gallery();
    let driver = &mut fixture.driver;
    driver.devices(BOTH, T);
    let hover = |driver: &mut Driver<_, _>, time_ms: u32, x: f64| {
        let now_ns = T + i64::from(time_ms) * 1_000_000;
        let moved = PointerSignal::Motion {
            time_ms,
            x,
            y: 400.0,
        };
        let waits = driver.pointer(moved, now_ns);
        driver.pointer(PointerSignal::Frame, now_ns);
        let next = driver.settle_hover(now_ns);
        driver.cursor_change();
        (waits, next)
    };
    let enter = PointerSignal::Enter {
        serial: 1,
        x: 300.0,
        y: 400.0,
    };
    driver.pointer(enter, T);
    // The first move gives the lists their room.
    hover(driver, 1, 300.0);
    let _serial = heap::exclusive();
    let mut answers = None;
    let ops = heap::ops_here(|| answers = Some(hover(driver, 2, 301.0)));
    assert_eq!(ops, 0, "a hover");
    assert!(
        matches!(answers, Some((None, Some(_)))),
        "the hover reached the app: {answers:?}"
    );
}

#[test]
fn an_app_with_no_curve_decays() {
    let fling: Rc<Cell<Option<Signal<FlingConfig>>>> = Rc::default();
    let kept = Rc::clone(&fling);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().fling));
            cx.element()
        }
    });
    let mut fixture = fixture_of(config);
    let fling = fling.get().expect("the root was built");
    let curve = fixture
        .driver
        .core
        .app_mut()
        .update(|| fling.get_untracked().curve);
    assert_eq!(curve, FlingCurve::Decay);
}

// ---- what comes between a press and its frame ----

/// A press of the left button whose frame has not come.
fn half_pressed() -> Window {
    let mut window = window();
    window.enter(ON);
    let time_ms = window.ms();
    window.pointer(&[PointerSignal::Button {
        time_ms,
        button: BTN_LEFT,
        state: PRESSED,
    }]);
    assert_eq!(window.seen(), ["hover true"]);
    window
}

#[test]
fn a_suspend_before_the_frame_drops_the_press() {
    let mut window = half_pressed();
    suspend(&mut window);
    show(&mut window);
    window.pointer(&[PointerSignal::Frame]);
    assert_eq!(window.seen(), ["hover false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_lost_pointer_before_the_frame_drops_the_press() {
    let mut window = half_pressed();
    offer(&mut window, false, true);
    window.pointer(&[PointerSignal::Frame]);
    assert_eq!(window.seen(), ["hover false"]);
    still_takes_input(&mut window);
}

#[test]
fn a_returned_pointer_needs_an_enter() {
    let mut window = pressed();
    offer(&mut window, false, true);
    offer(&mut window, true, true);
    window.seen();
    let time_ms = window.ms();
    let (x, y) = ON;
    window.pointer(&[
        PointerSignal::Motion { time_ms, x, y },
        PointerSignal::Frame,
    ]);
    window.button(BTN_LEFT, RELEASED);
    window.button(BTN_LEFT, PRESSED);
    window.finger(4.0);
    assert_eq!(window.seen(), [""; 0], "events of the pointer that went");
    still_takes_input(&mut window);
}

#[test]
fn two_buttons_tap_in_either_order() {
    for released in [[BTN_LEFT, BTN_SIDE], [BTN_SIDE, BTN_LEFT]] {
        for other in [BTN_SIDE, BTN_RIGHT] {
            let mut window = pressed();
            window.button(other, PRESSED);
            for button in released {
                window.button(if button == BTN_SIDE { other } else { button }, RELEASED);
            }
            assert_eq!(window.seen(), ["press false", "tap"], "{other:#x}");
            window.pointer(&[PointerSignal::Leave]);
            window.seen();
            still_takes_input(&mut window);
        }
    }
}

#[test]
fn a_mouse_beside_a_finger_clicks_after_it() {
    let mut window = touched();
    window.enter(ON);
    window.button(BTN_LEFT, PRESSED);
    window.touch_up(5);
    assert_eq!(window.seen(), ["hover true", "press false", "tap"]);
    window.button(BTN_LEFT, RELEASED);
    assert_eq!(window.seen(), [""; 0], "the finger came first");
    window.pointer(&[PointerSignal::Leave]);
    window.seen();
    still_takes_input(&mut window);
}

/// A driver whose app panics when its press ends.
fn panics_at_the_end_of_a_press() -> Fixture {
    let config = AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Percent(100.0),
                height: Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, || Visual::default().background(Rgba(10, 10, 10, 255)));
            cx.on_tap(root, || {});
            cx.on_press_change(root, |down| assert!(down, "the press ends"));
            root
        }
    });
    let mut fixture = fixture_of(config);
    fixture.driver.devices(BOTH, T);
    let down = PointerSignal::Button {
        time_ms: 10,
        button: BTN_LEFT,
        state: PRESSED,
    };
    let enter = PointerSignal::Enter {
        serial: 1,
        x: ON.0,
        y: ON.1,
    };
    for signal in [enter, PointerSignal::Frame, down, PointerSignal::Frame] {
        fixture.driver.pointer(signal, T);
    }
    fixture
}

#[test]
fn a_panic_while_input_ends_closes_the_window() {
    for suspends in [false, true] {
        let mut fixture = panics_at_the_end_of_a_press();
        guard_dispatch(&mut fixture.driver, |driver| {
            if suspends {
                let made = driver.configure(suspended(true), T, &mut None, |_, _, _| Err(()));
                assert!(made.is_ok(), "no backend is made");
            } else {
                driver.finish(0);
            }
        });
        assert_eq!(
            fixture.driver.exit_code(),
            Some(framebind_host::driver::DISPATCH_PANIC_EXIT_CODE)
        );
        assert!(fixture.driver.is_closed());
        let lines = fixture.lines();
        assert_eq!(
            lines.last().map(String::as_str),
            Some("window_dropped backend_dropped=true queue_closed=true"),
            "suspends={suspends}"
        );
    }
}

// ---- the speed of a drag whose events were read late ----

/// One step of a drag.
#[derive(Clone, Copy)]
enum Drag {
    Down,
    Move,
    Up,
}

/// Sends one step of a drag at (50, `y`), stamped `time_ms` and read at `now_ns`.
type SendDrag = fn(&mut Fixture, Drag, u32, f64, i64);

fn mouse_drag(fixture: &mut Fixture, step: Drag, time_ms: u32, y: f64, now_ns: i64) {
    let button = |state| PointerSignal::Button {
        time_ms,
        button: BTN_LEFT,
        state,
    };
    let signal = match step {
        Drag::Down => {
            let enter = PointerSignal::Enter {
                serial: 1,
                x: 50.0,
                y,
            };
            fixture.driver.pointer(enter, now_ns);
            button(PRESSED)
        }
        Drag::Move => PointerSignal::Motion {
            time_ms,
            x: 50.0,
            y,
        },
        Drag::Up => button(RELEASED),
    };
    fixture.driver.pointer(signal, now_ns);
    fixture.driver.pointer(PointerSignal::Frame, now_ns);
    fixture.driver.settle_hover(now_ns);
}

fn finger_drag(fixture: &mut Fixture, step: Drag, time_ms: u32, y: f64, now_ns: i64) {
    let (id, x) = (3, 50.0);
    let signal = match step {
        Drag::Down => TouchSignal::Down { time_ms, id, x, y },
        Drag::Move => TouchSignal::Motion { time_ms, id, x, y },
        Drag::Up => TouchSignal::Up { time_ms, id },
    };
    fixture.driver.touch(signal, now_ns);
    fixture.driver.touch(TouchSignal::Frame, now_ns);
}

/// A window whose root pans, and the velocity its last pan ended with, in dp/s.
fn panning() -> (Fixture, Rc<Cell<Option<f32>>>) {
    let ended: Rc<Cell<Option<f32>>> = Rc::default();
    let kept = Rc::clone(&ended);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Percent(100.0),
                height: Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            cx.on_pan(root, Axis::Vertical, move |pan| {
                if pan.phase == PanPhase::End {
                    kept.set(Some(pan.vy));
                }
            });
            root
        }
    });
    let mut fixture = fixture_of(config);
    fixture.driver.devices(BOTH, T);
    (fixture, ended)
}

/// The release velocity of a drag of 2 px every 10 ms, 200 px/s, whose first event is stamped
/// `first_ms`. The first `live` steps are read as they happen, the other ones together, each a
/// little after the one before.
fn drag_velocity(send: SendDrag, first_ms: u32, live: u32) -> f32 {
    const STEPS: u32 = 60;
    const STEP_MS: u32 = 10;
    let (mut fixture, ended) = panning();
    for step in 0..=STEPS {
        let now_ns = if step < live {
            T + i64::from(step * STEP_MS) * 1_000_000
        } else {
            T + i64::from(STEPS * STEP_MS) * 1_000_000 + i64::from(step) * 20_000
        };
        let drag = match step {
            0 => Drag::Down,
            STEPS => Drag::Up,
            _ => Drag::Move,
        };
        let time_ms = first_ms.wrapping_add(step * STEP_MS);
        send(
            &mut fixture,
            drag,
            time_ms,
            50.0 + f64::from(step) * 2.0,
            now_ns,
        );
    }
    ended.get().expect("the pan ended")
}

/// A stamp on no clock the host knows.
const OWN_BASE_MS: u32 = 4_000_000_000;
/// The frame clock's own ms at `T`, which a compositor's stamps are in practice.
const CLOCK_MS: u32 = (T / 1_000_000) as u32;

#[test]
fn a_stall_keeps_a_drags_velocity() {
    for send in [mouse_drag as SendDrag, finger_drag] {
        for first_ms in [OWN_BASE_MS, CLOCK_MS] {
            let velocity = drag_velocity(send, first_ms, 10);
            assert!((velocity - 200.0).abs() < 2.0, "{first_ms}: {velocity}");
        }
    }
}

#[test]
fn a_first_burst_never_flings_wild() {
    for send in [mouse_drag as SendDrag, finger_drag] {
        let velocity = drag_velocity(send, CLOCK_MS, 0);
        assert!((velocity - 200.0).abs() < 2.0, "the clock's: {velocity}");
        let velocity = drag_velocity(send, OWN_BASE_MS, 0);
        assert_eq!(velocity, 0.0, "a speed that cannot be told is none");
    }
}
