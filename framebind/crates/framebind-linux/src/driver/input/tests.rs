//! The seat's input through the driver to an app: what a click, a right click, a wheel notch, a
//! touchpad and a finger do, and that nothing stays open however it ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Axis, AxisScroll, BackEvent, BuildCx, Dimension, ElementId, FlingConfig, FlingCurve,
    LayoutStyle, Offsets, Position, Rgba, Signal, Visual, signal,
};
use framebind_host::AppConfig;
use framebind_host::testing::heap;

use super::super::guard_dispatch;
use super::super::tests::{FRAME_NS, Fixture, fixture_of, gallery, suspended};
use super::*;
use crate::wayland::cursor::{SHAPE_DEFAULT, SHAPE_TEXT};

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

/// A seat with a pointer and a touch screen.
const BOTH: Devices = Devices {
    pointer: true,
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
    cx.on_secondary_click(e, move |x, y| secondary(format!("secondary {x} {y}")));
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
    /// Sends `signals`, 10 ms after what was sent before; the answer to the last that had one.
    fn pointer(&mut self, signals: &[PointerSignal]) -> Option<NextWake> {
        self.now_ns += 10_000_000;
        let mut next = None;
        for signal in signals {
            next = self.fixture.driver.pointer(*signal, self.now_ns).or(next);
        }
        next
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

/// The pointer comes back and clicks, then a finger taps: both reach the target.
fn still_takes_input(window: &mut Window) {
    window.fixture.driver.devices(BOTH, window.now_ns);
    window.enter(ON);
    window.button(BTN_LEFT, PRESSED);
    window.button(BTN_LEFT, RELEASED);
    window.touch_down(9, ON);
    window.touch_up(9);
    assert_eq!(
        window.seen(),
        [
            "hover true",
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
    window
        .fixture
        .driver
        .devices(Devices { pointer, touch }, now_ns);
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
    window.button(BTN_RIGHT, RELEASED);
    assert_eq!(window.seen(), ["hover true", "secondary 50 50"]);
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
fn pointer_motion_makes_no_heap_operation() {
    let mut fixture = gallery();
    let driver = &mut fixture.driver;
    driver.devices(BOTH, T);
    let hover = |driver: &mut Driver<_>, time_ms: u32, x: f64| {
        let now_ns = T + i64::from(time_ms) * 1_000_000;
        let moved = PointerSignal::Motion {
            time_ms,
            x,
            y: 400.0,
        };
        let waits = driver.pointer(moved, now_ns);
        let next = driver.pointer(PointerSignal::Frame, now_ns);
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
        "the frame reached the app: {answers:?}"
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
