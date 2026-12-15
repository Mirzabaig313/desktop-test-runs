//! The buttons of a mouse and the scrolling of a wheel and a trackpad: each checked, and on the
//! time rule of a touch; and the fling curve of a host that runs no platform fling.

use super::*;
use crate::host::touch_input::FLAG_WINDOW_IS_OBSCURED;
use framebind_core::{
    FlingConfig, FlingCurve, LayoutStyle, PointerButton, ScrollInput, ScrollInputPhase,
};

/// A position every test scrolls at.
const AT_PX: f32 = 100.0;
/// A time the app trusts: after the first frame.
const T: i64 = 2 * FRAME_NS;

/// What the app's fling configuration is.
type Fling = Signal<FlingConfig>;

/// A host drawn once whose root takes every scroll and repaints for it.
fn scroll_host() -> (TestHost, Probe, Fling) {
    let fling: Rc<Cell<Option<Fling>>> = Rc::default();
    let kept = Rc::clone(&fling);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().fling));
            let root = cx.element();
            let moved = signal(0.0_f32);
            cx.bind_layout(root, || LayoutStyle {
                width: framebind_core::Dimension::Percent(100.0),
                height: framebind_core::Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, move || {
                framebind_core::Visual::default().background(framebind_core::Rgba(
                    if moved.get() == 0.0 { 10 } else { 200 },
                    10,
                    10,
                    255,
                ))
            });
            cx.on_scroll_input(root, framebind_core::Axis::Both, move |_| {
                moved.set(moved.get_untracked() + 1.0);
                true
            });
            root
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    (host, probe, fling.get().expect("the root was built"))
}

/// A wheel step down of 10 px at `time_ns`.
fn step(time_ns: i64) -> ScrollInput {
    ScrollInput::new(AT_PX, AT_PX, 0.0, 10.0, time_ns, ScrollInputPhase::Step)
}

#[test]
fn a_scroll_that_moves_wants_a_frame() {
    let (mut host, probe, _) = scroll_host();
    assert!(!host.core.frame_due, "a drawn host owes none");
    assert!(host.core.scroll_input(step(T)));
    assert!(host.core.frame_due, "the host draws the move");
    assert_eq!(host.core.last_touch_ns(), T, "the pointer's one clock");
    let (wanted, _) = draw(&mut host, &probe, 2);
    assert!(!wanted, "one step, one frame");
}

#[test]
fn scroll_time_never_moves_back() {
    let (mut host, _probe, _) = scroll_host();
    let base = 100_000_000_000;
    let mut last = host.core.last_touch_ns();
    // A time, jitter, a clock reset and no time, as the touch rule treats them.
    for (sent, expected) in [
        (base, base),
        (base - 1_000_000_000, base),
        (base - 20_000_000_000, base - 20_000_000_000),
        (0, base - 20_000_000_000),
    ] {
        host.core.scroll_input(step(sent));
        assert_eq!(host.core.last_touch_ns(), expected, "sent {sent}");
        assert_eq!(expected, touch_time(last, sent), "as touch_time says");
        last = host.core.last_touch_ns();
    }
}

#[test]
fn a_non_finite_scroll_changes_nothing() {
    let (mut host, _probe, _) = scroll_host();
    let before = host.core.last_touch_ns();
    let end = |velocity| ScrollInputPhase::End { velocity };
    let spoiled = |spoil: fn(&mut ScrollInput)| {
        let mut input = step(T);
        spoil(&mut input);
        input
    };
    for bad in [
        spoiled(|s| s.x_px = f32::NAN),
        spoiled(|s| s.y_px = f32::INFINITY),
        spoiled(|s| s.dx_px = f32::NEG_INFINITY),
        spoiled(|s| s.dy_px = f32::NAN),
        ScrollInput::new(AT_PX, AT_PX, 0.0, 0.0, T, end([f32::NAN, 0.0])),
        ScrollInput::new(AT_PX, AT_PX, 0.0, 0.0, T, end([0.0, f32::INFINITY])),
    ] {
        assert!(!host.core.scroll_input(bad), "{bad:?}");
    }
    assert!(!host.core.frame_due, "no handler ran");
    assert_eq!(host.core.last_touch_ns(), before, "nor did the time move");
}

#[test]
fn a_host_with_no_fling_decays() {
    let (mut host, _probe, fling) = scroll_host();
    let read = |host: &mut TestHost| host.core.app.update(|| fling.get_untracked());
    let limits = read(&mut host);
    for (chosen, curve) in [
        (FlingCurve::Host, FlingCurve::Decay),
        (FlingCurve::Spline, FlingCurve::Spline),
        (FlingCurve::Decay, FlingCurve::Decay),
    ] {
        host.core.run_own_flings(chosen);
        let set = read(&mut host);
        assert_eq!(set.curve, curve, "for {chosen:?}");
        assert_eq!(
            (set.min_speed, set.max_speed),
            (limits.min_speed, limits.max_speed),
            "the speed limits stay the framework's"
        );
    }
}

/// A mouse's sample at `AT_PX`.
fn mouse(action: i32, time_ns: i64) -> PointerSample {
    PointerSample::new(action, 0, TOOL_TYPE_MOUSE, AT_PX, AT_PX, time_ns)
}

/// The phase and the button of each event the app got since the last call.
fn sent(host: &mut TestHost) -> Vec<(PointerPhase, PointerButton)> {
    host.core
        .sent
        .drain(..)
        .map(|event| (event.phase, event.button))
        .collect()
}

#[test]
fn a_mouse_button_names_itself() {
    let (mut host, _probe, _) = scroll_host();
    host.core.mouse_button(
        mouse(ACTION_DOWN, T),
        PointerButton::Secondary,
        &mut NoAccent,
    );
    host.core.mouse_button(
        mouse(ACTION_UP, T + 1),
        PointerButton::Secondary,
        &mut NoAccent,
    );
    assert_eq!(
        sent(&mut host),
        [
            (PointerPhase::Down, PointerButton::Secondary),
            (PointerPhase::Up, PointerButton::Secondary),
        ],
        "with no cancel, which would end a primary press"
    );
    assert_eq!(host.core.last_touch_ns(), T + 1);
}

#[test]
fn the_primary_button_is_a_touch() {
    let (mut host, _probe, _) = scroll_host();
    for action in [ACTION_DOWN, ACTION_MOVE, ACTION_UP] {
        host.core
            .mouse_button(mouse(action, T), PointerButton::Primary, &mut NoAccent);
    }
    let pressed = sent(&mut host);
    for action in [ACTION_DOWN, ACTION_MOVE, ACTION_UP] {
        host.touch(mouse(action, T));
    }
    assert_eq!(pressed.len(), 4);
    assert_eq!(pressed, sent(&mut host));
}

#[test]
fn a_bad_button_sample_changes_nothing() {
    let (mut host, _probe, _) = scroll_host();
    let before = host.core.last_touch_ns();
    let spoiled = |spoil: fn(&mut PointerSample)| {
        let mut sample = mouse(ACTION_DOWN, T);
        spoil(&mut sample);
        sample
    };
    for bad in [
        spoiled(|s| s.x = f32::NAN),
        spoiled(|s| s.y = f32::INFINITY),
        spoiled(|s| s.pointer = -1),
        spoiled(|s| s.pointer = 32),
        spoiled(|s| s.action = ACTION_MOVE),
        spoiled(|s| s.action = 99),
    ] {
        assert!(
            !host
                .core
                .mouse_button(bad, PointerButton::Secondary, &mut NoAccent)
        );
    }
    assert_eq!(sent(&mut host), []);
    assert_eq!(host.core.last_touch_ns(), before, "nor did the time move");
}

/// A position on the target of [`button_host`], in px and in the target's dp.
const ON_PX: f32 = 40.0 * DENSITY;

/// A host drawn once whose root answers a tap, a secondary click and, while the signal is true,
/// a back. Each writes one line.
fn button_host() -> (TestHost, Signal<bool>, Rc<RefCell<Vec<String>>>) {
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let can_back: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let (log, kept) = (Rc::clone(&seen), Rc::clone(&can_back));
    let config = AppConfig::new(move || {
        let (log, kept) = (Rc::clone(&log), Rc::clone(&kept));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: framebind_core::Dimension::Percent(100.0),
                height: framebind_core::Dimension::Percent(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, || {
                framebind_core::Visual::default().background(framebind_core::Rgba(10, 10, 10, 255))
            });
            let enabled = signal(true);
            kept.set(Some(enabled));
            let (tap, secondary, back) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
            cx.on_tap(root, move || tap.borrow_mut().push("tap".into()));
            cx.on_secondary_click_at(root, move |x, y| {
                secondary.borrow_mut().push(format!("secondary {x} {y}"));
            });
            cx.on_back(root, enabled, move |event| {
                back.borrow_mut().push(format!("{event:?}"));
                true
            });
            root
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    let can_back = can_back.get().expect("the root was built");
    (host, can_back, seen)
}

/// Sends `action` of the mouse's `button` on the target.
fn send(host: &mut TestHost, button: PointerButton, action: i32) {
    let sample = PointerSample::new(action, 0, TOOL_TYPE_MOUSE, ON_PX, ON_PX, T);
    host.core.mouse_button(sample, button, &mut NoAccent);
}

fn click(host: &mut TestHost, button: PointerButton) {
    send(host, button, ACTION_DOWN);
    send(host, button, ACTION_UP);
}

#[test]
fn a_right_button_reaches_secondary_click() {
    let (mut host, _, seen) = button_host();
    click(&mut host, PointerButton::Secondary);
    assert_eq!(*seen.borrow(), ["secondary 40 40"], "and no tap");
}

#[test]
fn the_back_button_goes_back() {
    let (mut host, can_back, seen) = button_host();
    send(&mut host, PointerButton::Back, ACTION_DOWN);
    assert_eq!(seen.borrow().len(), 0, "not at the press");
    send(&mut host, PointerButton::Back, ACTION_UP);
    assert_eq!(*seen.borrow(), ["Invoked"]);
    host.core.app.update(|| can_back.set(false));
    click(&mut host, PointerButton::Back);
    assert_eq!(seen.borrow().len(), 1, "nothing at the app's root");
}

#[test]
fn another_button_leaves_a_press_to_tap() {
    let (mut host, _, seen) = button_host();
    send(&mut host, PointerButton::Primary, ACTION_DOWN);
    click(&mut host, PointerButton::Secondary);
    click(&mut host, PointerButton::Back);
    send(&mut host, PointerButton::Primary, ACTION_UP);
    assert_eq!(*seen.borrow(), ["tap"]);
}

#[test]
fn a_cancelled_press_blocks_no_button() {
    let (mut host, _, seen) = button_host();
    // A press whose release is lost.
    send(&mut host, PointerButton::Primary, ACTION_DOWN);
    click(&mut host, PointerButton::Secondary);
    assert_eq!(seen.borrow().len(), 0, "the press is still down");
    host.core.cancel_pointer(0, T);
    click(&mut host, PointerButton::Secondary);
    assert_eq!(*seen.borrow(), ["secondary 40 40"]);
}

/// A platform's dead key that counts how often it is dropped and settled.
#[derive(Default)]
struct HeldAccent {
    dropped: u32,
    settled: u32,
}

impl AccentHold for HeldAccent {
    fn drop_accent(&mut self, _app: &mut App) -> bool {
        self.dropped += 1;
        true
    }

    fn settle_accent(&mut self, _app: &mut App) -> bool {
        self.settled += 1;
        true
    }
}

/// How often `action` of `button` drops a held accent.
fn drops(host: &mut TestHost, button: PointerButton, action: i32) -> u32 {
    let mut accent = HeldAccent::default();
    let sample = PointerSample::new(action, 0, TOOL_TYPE_MOUSE, ON_PX, ON_PX, T);
    host.core.frame_due = false;
    host.core.mouse_button(sample, button, &mut accent);
    assert_eq!(accent.settled, 0);
    assert!(
        accent.dropped == 0 || host.core.frame_due,
        "the field changed"
    );
    accent.dropped
}

#[test]
fn a_primary_press_drops_the_accent() {
    let (mut host, _, _) = button_host();
    assert_eq!(drops(&mut host, PointerButton::Primary, ACTION_DOWN), 1);
    assert_eq!(drops(&mut host, PointerButton::Primary, ACTION_UP), 0);
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        assert_eq!(drops(&mut host, button, ACTION_DOWN), 0, "{button:?}");
        assert_eq!(drops(&mut host, button, ACTION_UP), 0, "{button:?}");
    }
}

#[test]
fn a_back_click_drops_the_accent() {
    let (mut host, can_back, _) = button_host();
    assert_eq!(drops(&mut host, PointerButton::Back, ACTION_DOWN), 0);
    assert_eq!(drops(&mut host, PointerButton::Back, ACTION_UP), 1);
    host.core.app.update(|| can_back.set(false));
    drops(&mut host, PointerButton::Back, ACTION_DOWN);
    assert_eq!(
        drops(&mut host, PointerButton::Back, ACTION_UP),
        0,
        "nothing goes back at the app's root"
    );
}

/// Sends `action` of `button` with the window covered where the pointer is.
fn send_covered(host: &mut TestHost, button: PointerButton, action: i32) {
    let sample = PointerSample::new(action, 0, TOOL_TYPE_MOUSE, ON_PX, ON_PX, T)
        .with_flags(FLAG_WINDOW_IS_OBSCURED);
    host.core.mouse_button(sample, button, &mut NoAccent);
}

#[test]
fn a_covered_click_is_dropped() {
    let (mut host, _, seen) = button_host();
    for button in [PointerButton::Secondary, PointerButton::Back] {
        send_covered(&mut host, button, ACTION_DOWN);
        send(&mut host, button, ACTION_UP);
        assert_eq!(seen.borrow().len(), 0, "{button:?} pressed while covered");
        send(&mut host, button, ACTION_DOWN);
        send_covered(&mut host, button, ACTION_UP);
        assert_eq!(seen.borrow().len(), 0, "{button:?} released while covered");
    }
    click(&mut host, PointerButton::Secondary);
    assert_eq!(*seen.borrow(), ["secondary 40 40"]);
}

#[test]
fn a_covered_right_click_leaves_the_press() {
    let (mut host, _, seen) = button_host();
    send(&mut host, PointerButton::Primary, ACTION_DOWN);
    send_covered(&mut host, PointerButton::Secondary, ACTION_DOWN);
    send(&mut host, PointerButton::Primary, ACTION_UP);
    assert_eq!(*seen.borrow(), ["tap"]);
}

#[test]
fn an_app_may_accept_covered_clicks() {
    let mut config = AppConfig::new(|| |cx: &mut BuildCx| cx.element());
    config = config.accept_obscured_touches();
    let (mut host, _probe, _) = attached_with(config);
    send_covered(&mut host, PointerButton::Secondary, ACTION_DOWN);
    assert_eq!(
        sent(&mut host),
        [(PointerPhase::Down, PointerButton::Secondary)]
    );
}
