//! The frame clock, springs, tweens and timers, driven through an [`App`]'s frames.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_text::{Font, TextPainter};

use super::{
    Animated, Easing, SpringConfig, Ticker, Tween, after, frame_time, spring, ticker, tween,
};
use crate::{
    App, BuildCx, Dimension, FrameOutput, LayoutStyle, PointerEvent, PointerPhase, Signal,
    create_scope, effect, signal,
};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;
const FRAME: i64 = 16 * MS;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An app whose root view runs `make` (in the view scope) and draws one empty element. The
/// first frame, at time 0, is drawn.
fn app_with<T: 'static>(make: impl FnOnce() -> T + 'static) -> (App, T) {
    let slot = Rc::new(RefCell::new(None));
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        *s.borrow_mut() = Some(make());
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let made = slot.borrow_mut().take().expect("built");
    (app, made)
}

/// A spring following a signal that starts at 0.
fn spring_app(config: SpringConfig) -> (App, Signal<f32>, Animated) {
    let (app, (target, anim)) = app_with(move || {
        let target = signal(0.0_f32);
        (target, spring(move || target.get(), config))
    });
    (app, target, anim)
}

fn value(app: &mut App, a: Animated) -> f32 {
    app.update(|| a.get_untracked())
}

/// Draws frames every 16 ms after `t` until none is wanted, collecting the value after each.
/// Returns the values and the last frame time. (Nothing here reads the value, so the frame
/// where it settles may draw nothing.)
fn run_until_idle(app: &mut App, a: Animated, t: i64) -> (Vec<f32>, i64) {
    run_for(app, a, t, 1000)
}

/// [`run_until_idle`], for at most `max_frames` frames.
fn run_for(app: &mut App, a: Animated, mut t: i64, max_frames: usize) -> (Vec<f32>, i64) {
    let mut values = Vec::new();
    for _ in 0..max_frames {
        t += FRAME;
        let wants_next = wants_next(app.frame(t));
        values.push(value(app, a));
        if !wants_next {
            return (values, t);
        }
    }
    panic!("the animation never settled");
}

/// An app whose 100 × 100 dp root calls `on_tap` when tapped. The first frame, at 0, is drawn.
fn tap_app(on_tap: impl FnMut() + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.on_tap(root, on_tap);
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    app
}

fn tap(app: &mut App, down_ns: i64, up_ns: i64) {
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        50.0,
        50.0,
        down_ns,
    ));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 50.0, 50.0, up_ns));
}

fn wants_next(frame: Option<FrameOutput>) -> bool {
    frame.is_some_and(|f| f.wants_next)
}

#[test]
fn spring_settles_to_target_and_stops_wanting_frames() {
    let (mut app, target, anim) = spring_app(SpringConfig::GENTLE);
    assert_eq!(value(&mut app, anim), 0.0, "a spring starts at its target");

    app.update(|| target.set(100.0));
    let (values, t) = run_until_idle(&mut app, anim, 0);
    assert!(values.len() > 10, "it animated over several frames");
    assert_eq!(
        values[0], 0.0,
        "the first frame after idle does not advance it"
    );
    assert!(values[1] > 0.0);
    assert_eq!(
        value(&mut app, anim),
        100.0,
        "it snaps to the target when settled"
    );
    assert_eq!(app.update(|| anim.velocity()), 0.0);
    assert!(
        app.frame(t + FRAME).is_none(),
        "a settled spring wants no frames"
    );
}

#[test]
fn spring_retarget_keeps_velocity() {
    let (mut app, target, anim) = spring_app(SpringConfig::SNAPPY);
    app.update(|| target.set(100.0));
    let mut t = 0;
    for _ in 0..6 {
        t += FRAME;
        app.frame(t).expect("moving");
    }
    let x0 = value(&mut app, anim);
    let v0 = app.update(|| anim.velocity());
    assert!(x0 > 0.0 && x0 < 100.0, "mid-flight: {x0}");
    assert!(v0 > 100.0, "moving fast towards the target: {v0}");

    app.update(|| target.set(200.0));
    assert_eq!(
        app.update(|| anim.velocity()),
        v0,
        "a new target keeps the velocity"
    );
    assert_eq!(value(&mut app, anim), x0, "and the position");

    t += FRAME;
    app.frame(t).expect("still moving");
    let x1 = value(&mut app, anim);
    // Starting again from rest would move it by about ½·k·d·dt² ≈ 12; carrying the velocity
    // moves it by at least v·dt.
    assert!(x1 - x0 > v0 * 0.016, "moved {} from {x0}", x1 - x0);
    let (_, _) = run_until_idle(&mut app, anim, t);
    assert_eq!(value(&mut app, anim), 200.0);
}

#[test]
fn critically_damped_never_overshoots() {
    let (mut app, target, anim) = spring_app(SpringConfig::SNAPPY);
    app.update(|| target.set(100.0));
    let (values, _) = run_until_idle(&mut app, anim, 0);
    for pair in values.windows(2) {
        assert!(pair[1] >= pair[0], "monotonic: {pair:?}");
    }
    assert!(values.iter().all(|&v| v <= 100.0), "never past the target");
    assert_eq!(*values.last().expect("frames"), 100.0);
}

#[test]
fn bouncy_overshoots_then_settles() {
    let (mut app, target, anim) = spring_app(SpringConfig::BOUNCY);
    app.update(|| target.set(100.0));
    let (values, t) = run_until_idle(&mut app, anim, 0);
    let max = values.iter().copied().fold(f32::MIN, f32::max);
    // Ratio 0.6 overshoots by e^(−πζ/√(1−ζ²)) ≈ 9.5 %.
    assert!(max > 105.0 && max < 112.0, "overshoot to {max}");
    assert_eq!(*values.last().expect("frames"), 100.0);
    assert!(app.frame(t + FRAME).is_none());
}

#[test]
fn standard_accelerate_follows_its_curve() {
    // Sampled cubic-bezier(0.3, 0, 1, 1), solved independently by bisection to 1e-6.
    let accelerate = [
        (0.1, 0.027562),
        (0.25, 0.128502),
        (0.4, 0.266694),
        (0.5, 0.372029),
        (0.6, 0.485345),
        (0.75, 0.667568),
        (0.9, 0.862556),
    ];
    for (x, y) in accelerate {
        let got = Easing::StandardAccelerate.ease(x);
        assert!(
            (got - y).abs() < 1e-3,
            "StandardAccelerate({x}) = {got}, want {y}"
        );
    }
}

#[test]
fn fast_out_slow_in_follows_its_curve() {
    // Sampled cubic-bezier(0.4, 0, 0.2, 1), solved independently by bisection to 1e-6: Compose's
    // `FastOutSlowInEasing`.
    let curve = [(0.25, 0.236587), (0.5, 0.775561), (0.75, 0.959368)];
    for (x, y) in curve {
        let got = Easing::FastOutSlowIn.ease(x);
        assert!(
            (got - y).abs() < 1e-3,
            "FastOutSlowIn({x}) = {got}, want {y}"
        );
    }
    assert_eq!(Easing::FastOutSlowIn.ease(0.0), 0.0);
    assert_eq!(Easing::FastOutSlowIn.ease(1.0), 1.0);
}

#[test]
fn tween_follows_easing_curve() {
    // Sampled cubic-bezier(0.2, 0, 0, 1), solved independently by bisection to 1e-6.
    let standard = [
        (0.1, 0.15625),
        (0.2, 0.5),
        (0.25, 0.60722),
        (0.4, 0.802284),
        (0.5, 0.877834),
        (0.75, 0.97548),
        (0.9, 0.996459),
    ];
    for (x, y) in standard {
        let got = Easing::Standard.ease(x);
        assert!((got - y).abs() < 1e-3, "Standard({x}) = {got}, want {y}");
    }
    for easing in [
        Easing::Linear,
        Easing::EaseOut,
        Easing::EaseInOut,
        Easing::Standard,
        Easing::StandardAccelerate,
        Easing::FastOutSlowIn,
    ] {
        assert_eq!(easing.ease(0.0), 0.0, "{easing:?}");
        assert_eq!(easing.ease(1.0), 1.0, "{easing:?}");
        assert_eq!(easing.ease(-1.0), 0.0, "clamped below");
        assert_eq!(easing.ease(2.0), 1.0, "clamped above");
        assert_eq!(easing.ease(f32::NAN), 0.0, "NaN is the start");
    }
    assert!((Easing::Linear.ease(0.3) - 0.3).abs() < 1e-6);
    assert!((Easing::EaseOut.ease(0.5) - 0.875).abs() < 1e-6);
    assert!((Easing::EaseInOut.ease(0.25) - 0.0625).abs() < 1e-6);
    assert!((Easing::EaseInOut.ease(0.75) - 0.9375).abs() < 1e-6);

    let (mut app, (target, anim)) = app_with(|| {
        let target = signal(0.0_f32);
        let t = Tween {
            duration_ms: 160.0,
            easing: Easing::Standard,
        };
        (target, tween(move || target.get(), t))
    });
    app.update(|| target.set(100.0));
    let mut t = FRAME;
    app.frame(t).expect("started");
    assert_eq!(
        value(&mut app, anim),
        0.0,
        "the first frame after idle is the start"
    );
    let mut seen = Vec::new();
    for _ in 0..10 {
        t += FRAME;
        let wants = wants_next(app.frame(t));
        seen.push((value(&mut app, anim), wants));
    }
    let close = |got: f32, want: f32| (got - want).abs() < 1e-2;
    assert!(close(seen[0].0, 15.625), "10 %: {}", seen[0].0);
    assert!(close(seen[1].0, 50.0), "20 %: {}", seen[1].0);
    assert!(close(seen[4].0, 87.7834), "50 %: {}", seen[4].0);
    assert!(close(seen[8].0, 99.6459), "90 %: {}", seen[8].0);
    assert_eq!(seen[9], (100.0, false), "done at its duration");
    assert!(seen[..9].iter().all(|&(_, wants)| wants));
}

#[test]
fn stalled_frame_is_capped() {
    let start = |app: &mut App, target: Signal<f32>| {
        app.update(|| target.set(100.0));
        app.frame(FRAME).expect("started");
    };
    let (mut stalled, target, a) = spring_app(SpringConfig::SNAPPY);
    start(&mut stalled, target);
    let frame = stalled.frame(FRAME + 5_000 * MS).expect("a late frame");
    assert!(frame.wants_next, "5 s were cut to 64 ms, so it still moves");
    let after_stall = value(&mut stalled, a);

    let (mut smooth, target, b) = spring_app(SpringConfig::SNAPPY);
    start(&mut smooth, target);
    for i in 1..=4 {
        smooth.frame(FRAME + i * FRAME).expect("moving");
    }
    let after_64ms = value(&mut smooth, b);
    assert!(after_stall < 100.0);
    assert!(
        (after_stall - after_64ms).abs() < 1e-3,
        "{after_stall} vs {after_64ms}"
    );
}

#[test]
fn timer_fires_at_deadline_and_reports_next_deadline() {
    let (mut app, fired) = app_with(|| {
        let fired = Rc::new(Cell::new(0));
        let f = fired.clone();
        after(500.0, move || f.set(f.get() + 1));
        fired
    });
    assert_eq!(app.next_deadline_ns(), Some(500 * MS));
    assert!(app.frame(FRAME).is_none(), "a far timer wants no frames");

    assert!(app.frame(499 * MS).is_some(), "due within a frame: wanted");
    assert_eq!(fired.get(), 0);
    app.frame(500 * MS);
    assert_eq!(fired.get(), 1);
    assert_eq!(app.next_deadline_ns(), None);
    app.frame(1_000 * MS);
    assert_eq!(fired.get(), 1, "one-shot");

    // Only frames fire timers.
    let f = fired.clone();
    app.update(|| after(0.0, move || f.set(f.get() + 10)));
    app.update(|| {});
    assert_eq!(fired.get(), 1);
    app.frame(1_000 * MS);
    assert_eq!(fired.get(), 11);
}

#[test]
fn timer_set_in_a_handler_counts_from_the_event_time() {
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    // A 10 s idle gap: the tap's own time counts, not the last frame's.
    tap(&mut app, 10_000 * MS, 10_010 * MS);
    assert_eq!(app.next_deadline_ns(), Some(10_110 * MS));
    app.frame(10_020 * MS);
    app.frame(10_109 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(10_110 * MS);
    assert_eq!(fired.get(), 1);
}

#[test]
fn timer_set_between_frames_counts_from_the_next_frame() {
    let (mut app, fired) = app_with(|| Rc::new(Cell::new(false)));
    // The host clock is at 10 s, but the app last saw a frame at 0.
    let f = fired.clone();
    app.update(|| {
        after(100.0, move || f.set(true));
    });
    assert_eq!(
        app.next_deadline_ns(),
        Some(0),
        "it asks for a frame now, to count from"
    );
    app.frame(10_000 * MS);
    assert!(
        !fired.get(),
        "it counts from that frame, so it is not due yet"
    );
    assert_eq!(app.next_deadline_ns(), Some(10_100 * MS));
    app.frame(10_099 * MS);
    assert!(!fired.get());
    app.frame(10_100 * MS);
    assert!(fired.get());
}

#[test]
fn timer_disposed_with_scope_never_fires() {
    let (mut app, ()) = app_with(|| ());
    let token = Rc::new(());
    let fired = Rc::new(Cell::new(false));
    let (f, tk) = (fired.clone(), token.clone());
    let scope = app.update(|| {
        let scope = create_scope(None);
        scope.run(|| {
            after(100.0, move || {
                let _keep = &tk;
                f.set(true);
            })
        });
        scope
    });
    app.frame(0);
    assert_eq!(app.next_deadline_ns(), Some(100 * MS));
    app.update(|| scope.dispose());
    assert_eq!(app.next_deadline_ns(), None);
    assert_eq!(Rc::strong_count(&token), 1, "the callback was dropped");
    app.frame(200 * MS);
    assert!(!fired.get());
}

#[test]
fn timer_runs_in_the_scope_that_set_it() {
    let (mut app, ()) = app_with(|| ());
    let inner = Rc::new(Cell::new(None));
    let i = inner.clone();
    let scope = app.update(|| {
        let scope = create_scope(None);
        scope.run(|| after(10.0, move || i.set(Some(signal(1)))));
        scope
    });
    app.frame(0);
    app.frame(10 * MS);
    let made = inner.get().expect("fired");
    assert!(app.update(|| made.is_alive()));
    app.update(|| scope.dispose());
    assert!(
        !app.update(|| made.is_alive()),
        "what the timer made belongs to its scope"
    );
}

#[test]
fn what_a_timer_made_goes_at_the_next_timer_of_its_scope() {
    let (mut app, ()) = app_with(|| ());
    let made = Rc::new(RefCell::new(Vec::new()));
    let scope = app.update(|| create_scope(None));
    for n in 1..=2 {
        let m = made.clone();
        app.update(|| scope.run(|| after(0.0, move || m.borrow_mut().push(signal(n)))));
        app.frame(n * FRAME);
    }
    let made = made.borrow().clone();
    assert!(!app.update(|| made[0].is_alive()), "the first run's went");
    assert!(app.update(|| made[1].is_alive()), "the last run's lives on");
}

#[test]
fn the_scopes_timer_callbacks_ran_in_follow_their_owners() {
    // Short-lived owners (rows, screens) that each ran a timer: the clock does not keep one
    // entry per owner it ever saw.
    let (mut app, ()) = app_with(|| ());
    let live = app.live_reactive_nodes();
    for n in 1..=1000 {
        let scope = app.update(|| {
            let scope = create_scope(None);
            scope.run(|| {
                after(0.0, || {
                    signal(0);
                })
            });
            scope
        });
        app.frame(n * FRAME);
        app.update(|| scope.dispose());
    }
    assert_eq!(app.live_reactive_nodes(), live);
    assert!(
        app.timer_owners() <= 16,
        "{} owners kept",
        app.timer_owners()
    );
}

#[test]
fn idle_app_wants_no_frames() {
    let (mut app, (anim, fired)) = app_with(|| {
        let anim = spring(|| 5.0, SpringConfig::BOUNCY);
        let _tween = tween(
            || 3.0,
            Tween {
                duration_ms: 100.0,
                easing: Easing::EaseOut,
            },
        );
        let fired = Rc::new(Cell::new(false));
        let f = fired.clone();
        after(60_000.0, move || f.set(true));
        (anim, fired)
    });
    assert_eq!(value(&mut app, anim), 5.0);
    for i in 1..=3 {
        assert!(app.frame(i * FRAME).is_none(), "frame {i}");
    }
    assert_eq!(app.next_deadline_ns(), Some(60_000 * MS));
    assert!(!fired.get());
}

#[test]
fn frame_time_is_written_before_effects_run() {
    let (mut app, seen) = app_with(|| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        effect(move || s.borrow_mut().push(frame_time().get()));
        seen
    });
    app.frame(5 * MS);
    app.frame(5 * MS);
    app.frame(3 * MS);
    app.frame(21 * MS);
    assert_eq!(
        *seen.borrow(),
        vec![0, 5 * MS, 3 * MS, 21 * MS],
        "once per new frame time, whichever way it moved"
    );
    assert_eq!(app.update(|| frame_time().get_untracked()), 21 * MS);
}

#[test]
fn spring_disposed_with_its_scope_stops_wanting_frames() {
    let (mut app, ()) = app_with(|| ());
    let (scope, target, anim) = app.update(|| {
        let scope = create_scope(None);
        let target = signal(0.0_f32);
        let anim = scope.run(|| spring(move || target.get(), SpringConfig::GENTLE));
        (scope, target, anim)
    });
    app.update(|| target.set(50.0));
    app.frame(FRAME).expect("moving");
    app.frame(2 * FRAME).expect("moving");
    app.update(|| scope.dispose());
    assert!(!app.update(|| anim.is_alive()));
    assert_eq!(app.update(|| anim.velocity()), 0.0);
    // Handing off to a dead animation does nothing.
    app.update(|| {
        anim.set_velocity(10.0);
        anim.set_position(1.0);
        anim.snap_to_target();
    });
    assert!(app.frame(3 * FRAME).is_none());
}

#[test]
fn position_and_velocity_hand_off() {
    let (mut app, _target, anim) = spring_app(SpringConfig::SNAPPY);
    // A fling's velocity handed to a spring at rest: it moves away, then comes back.
    app.update(|| anim.set_velocity(2_000.0));
    assert_eq!(app.update(|| anim.velocity()), 2_000.0);
    let (values, t) = run_until_idle(&mut app, anim, 0);
    let max = values.iter().copied().fold(f32::MIN, f32::max);
    assert!(max > 10.0, "the velocity carried it out to {max}");
    assert_eq!(*values.last().expect("frames"), 0.0);

    // A jump shows at once and springs back from there.
    app.update(|| anim.set_position(40.0));
    assert_eq!(value(&mut app, anim), 40.0);
    let frame = app.frame(t + FRAME).expect("moving");
    assert!(frame.wants_next);
    app.update(|| anim.snap_to_target());
    assert_eq!(value(&mut app, anim), 0.0);
    assert_eq!(app.update(|| anim.velocity()), 0.0);
    assert!(app.frame(t + 2 * FRAME).is_none());
}

#[test]
fn non_finite_inputs_never_panic() {
    let (mut app, (target, sprung, tweened)) = app_with(|| {
        let target = signal(0.0_f32);
        let bad = SpringConfig {
            stiffness: f32::NAN,
            damping_ratio: -3.0,
        };
        let sprung = spring(move || target.get(), bad);
        let bad_tween = Tween {
            duration_ms: f32::NAN,
            easing: Easing::Standard,
        };
        let tweened = tween(move || target.get(), bad_tween);
        after(f32::NAN, || {});
        after(f32::INFINITY, || {});
        after(-5.0, || {});
        (target, sprung, tweened)
    });
    app.update(|| {
        target.set(f32::NAN);
        sprung.set_position(f32::INFINITY);
        sprung.set_velocity(f32::NAN);
    });
    app.update(|| target.set(10.0));
    let mut t = 0;
    for _ in 0..200 {
        t += FRAME;
        app.frame(t);
    }
    app.frame(i64::MAX);
    app.pointer(PointerEvent::cancel(i64::MIN));
    assert_eq!(value(&mut app, sprung), 10.0);
    assert_eq!(
        value(&mut app, tweened),
        10.0,
        "a tween with no duration jumps"
    );
}

#[test]
fn time_jumps_neither_freeze_nor_spin() {
    let (mut app, target, anim) = spring_app(SpringConfig::SNAPPY);
    app.update(|| target.set(100.0));
    app.frame(FRAME);
    app.frame(i64::MAX);
    // Back to the real clock: the new time is the base, and the spring carries on.
    let (values, t) = run_until_idle(&mut app, anim, 0);
    assert!(values.len() > 5, "it still animates: {values:?}");
    assert_eq!(value(&mut app, anim), 100.0);
    assert!(app.frame(t + FRAME).is_none());

    // A jump forward of over 10 s steps by 0, not by a capped 64 ms.
    app.update(|| target.set(0.0));
    app.frame(t + 2 * FRAME);
    app.frame(t + 3 * FRAME);
    let before = value(&mut app, anim);
    app.frame(t + 3 * FRAME + 60_000 * MS);
    assert_eq!(value(&mut app, anim), before);

    // A pointer event from a broken clock does not poison later timers.
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    app.pointer(PointerEvent::cancel(i64::MAX));
    let base = 20_000 * MS;
    tap(&mut app, base, base + 10 * MS);
    app.frame(base + 20 * MS);
    assert!(
        app.frame(base + 50 * MS).is_none(),
        "60 ms early: no frames wanted"
    );
    app.frame(base + 109 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(base + 110 * MS);
    assert_eq!(fired.get(), 1);
}

#[test]
fn poisoned_event_time_does_not_anchor_timers() {
    // A tap whose Up carries a broken (huge) time: a timer set by its handler must count from
    // the next frame, not from the broken time (which saturates and then fires at once).
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    let base = 1_000 * MS;
    tap(&mut app, base, i64::MAX);
    app.frame(base + 20 * MS);
    assert_eq!(fired.get(), 0, "not early");
    app.frame(base + 119 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(base + 120 * MS);
    assert_eq!(fired.get(), 1, "100 ms after the frame it counted from");

    // An event over 10 s before the latest known time (a clock reset) does not anchor either.
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        50.0,
        50.0,
        20_000 * MS,
    ));
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        50.0,
        50.0,
        5_000 * MS,
    ));
    assert_eq!(app.next_deadline_ns(), Some(5_000 * MS), "due at once");
    app.frame(5_020 * MS);
    app.frame(5_119 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(5_120 * MS);
    assert_eq!(fired.get(), 1);

    // More than a day ahead is not a real idle gap.
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    let day = 86_400_000 * MS;
    tap(&mut app, 1_000 * MS, 1_000 * MS + day + MS);
    app.frame(1_020 * MS);
    app.frame(1_119 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(1_120 * MS);
    assert_eq!(fired.get(), 1);
}

#[test]
fn event_after_a_long_idle_anchors_timers() {
    // The app drew its last frame at 0 and idled; a Down 11 s later sets a timer in its press
    // handler. It counts from the Down, not from the frame the Down asks for.
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.on_press_change(root, move |down| {
                if down {
                    let f = f.clone();
                    after(100.0, move || f.set(f.get() + 1));
                }
            });
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        50.0,
        50.0,
        11_000 * MS,
    ));
    assert_eq!(app.next_deadline_ns(), Some(11_100 * MS));
    app.frame(11_016 * MS);
    app.frame(11_099 * MS);
    assert_eq!(fired.get(), 0);
    app.frame(11_100 * MS);
    assert_eq!(fired.get(), 1);
}

#[test]
fn huge_velocity_keeps_the_value_finite() {
    let (mut app, _target, anim) = spring_app(SpringConfig::SNAPPY);
    app.update(|| {
        anim.set_position(f32::MAX);
        anim.set_velocity(f32::MAX);
    });
    for i in 1..=4 {
        app.frame(i * FRAME);
        let (x, v) = app.update(|| (anim.get_untracked(), anim.velocity()));
        assert!(x.is_finite() && v.is_finite(), "frame {i}: {x}, {v}");
    }
}

#[test]
fn extreme_configs_settle_in_bounded_time() {
    let configs = [
        (1e-6, 0.0),
        (1e-6, 1e6),
        (1e9, 1e6),
        (1e9, 0.0),
        (25.0, 0.05),
        (25.0, 10.0),
    ];
    for (stiffness, damping_ratio) in configs {
        let config = SpringConfig {
            stiffness,
            damping_ratio,
        };
        let (mut app, target, anim) = spring_app(config);
        app.update(|| target.set(100.0));
        // 60 s of 16 ms frames.
        let (_, _) = run_for(&mut app, anim, 0, 3_750);
        assert_eq!(value(&mut app, anim), 100.0, "{config:?}");
    }
}

#[test]
fn timer_handle_cancels_and_reports_pending() {
    let (mut app, ()) = app_with(|| ());
    let token = Rc::new(());
    let fired = Rc::new(Cell::new(0));
    let (f, tk) = (fired.clone(), token.clone());
    let cancelled = app.update(|| {
        after(100.0, move || {
            let _keep = &tk;
            f.set(f.get() + 1);
        })
    });
    let f = fired.clone();
    let kept = app.update(|| after(10.0, move || f.set(f.get() + 10)));
    let f = fired.clone();
    // Dropping a handle does not cancel its timer.
    app.update(|| {
        let _ = after(10.0, move || f.set(f.get() + 100));
    });
    assert!(app.update(|| cancelled.is_pending() && kept.is_pending()));

    app.frame(0);
    app.update(|| cancelled.cancel());
    assert!(!app.update(|| cancelled.is_pending()));
    assert_eq!(Rc::strong_count(&token), 1, "the callback was dropped");
    assert_eq!(app.next_deadline_ns(), Some(10 * MS));

    app.frame(200 * MS);
    assert_eq!(fired.get(), 110);
    assert!(!app.update(|| kept.is_pending()), "fired");
    app.update(|| {
        kept.cancel();
        cancelled.cancel();
    });
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn is_running_follows_the_motion() {
    let (mut app, (target, sprung, tweened)) = app_with(|| {
        let target = signal(0.0_f32);
        let t = Tween {
            duration_ms: 100.0,
            easing: Easing::Linear,
        };
        (
            target,
            spring(move || target.get(), SpringConfig::SNAPPY),
            tween(move || target.get(), t),
        )
    });
    assert!(!app.update(|| sprung.is_running() || tweened.is_running()));
    app.update(|| target.set(10.0));
    assert!(app.update(|| sprung.is_running() && tweened.is_running()));
    let (_, t) = run_until_idle(&mut app, sprung, 0);
    assert!(!app.update(|| sprung.is_running() || tweened.is_running()));
    app.update(|| sprung.set_velocity(5.0));
    assert!(app.update(|| sprung.is_running()));
    app.update(|| sprung.snap_to_target());
    assert!(!app.update(|| sprung.is_running()));
    app.frame(t + FRAME);
}

// ---- tickers ----

type Calls = Rc<RefCell<Vec<f32>>>;

/// A ticker that logs each `dt_ms` and stops after `frames` calls.
fn ticker_app(frames: usize) -> (App, Ticker, Calls) {
    let calls: Calls = Rc::default();
    let c = calls.clone();
    let (app, t) = app_with(move || {
        ticker(move |dt| {
            c.borrow_mut().push(dt);
            c.borrow().len() < frames
        })
    });
    (app, t, calls)
}

#[test]
fn ticker_runs_each_frame_until_it_returns_false() {
    let (mut app, t, calls) = ticker_app(3);
    assert!(app.frame(FRAME).is_none(), "stopped: no frames");
    assert!(calls.borrow().is_empty());
    // Started outside a frame or event: the first call gets 0.
    app.update(|| t.start());
    assert!(wants_next(app.frame(2 * FRAME)));
    assert!(wants_next(app.frame(3 * FRAME)));
    // A stalled frame counts as 64 ms at most; the third call returns false.
    assert!(!wants_next(app.frame(10 * FRAME)));
    assert_eq!(*calls.borrow(), [0.0, 16.0, 64.0]);
    assert!(!app.update(|| t.is_running()));
    assert!(app.frame(11 * FRAME).is_none(), "idle once it stopped");

    // A backwards frame time steps by 0.
    let (mut app, t, calls) = ticker_app(10);
    app.update(|| t.start());
    app.frame(5 * FRAME);
    app.frame(4 * FRAME);
    app.frame(5 * FRAME);
    assert_eq!(*calls.borrow(), [0.0, 0.0, 16.0]);
}

#[test]
fn ticker_started_by_an_event_counts_from_its_time() {
    let calls: Calls = Rc::default();
    let c = calls.clone();
    let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
    let s = slot.clone();
    let mut app = tap_app(move || {
        if let Some(t) = s.get() {
            t.start();
        }
    });
    let t = app.update(|| {
        ticker(move |dt| {
            c.borrow_mut().push(dt);
            true
        })
    });
    slot.set(Some(t));
    tap(&mut app, 100 * MS, 105 * MS);
    app.frame(113 * MS);
    app.frame(129 * MS);
    assert_eq!(*calls.borrow(), [8.0, 16.0], "from the Up at 105 ms");
    app.update(|| t.stop());
    assert!(app.frame(145 * MS).is_none());
}

#[test]
fn ticker_dies_with_its_scope_and_a_panic_stops_it() {
    let calls: Calls = Rc::default();
    let c = calls.clone();
    let (mut app, (scope, t)) = app_with(move || {
        let scope = create_scope(None);
        let t = scope.run(|| {
            ticker(move |dt| {
                c.borrow_mut().push(dt);
                true
            })
        });
        (scope, t)
    });
    app.update(|| t.start());
    app.frame(FRAME);
    app.update(|| scope.dispose());
    assert!(!app.update(|| t.is_running()));
    assert!(
        app.frame(2 * FRAME).is_none(),
        "a dead ticker asks for nothing"
    );
    assert_eq!(calls.borrow().len(), 1);
    app.update(|| t.start());
    assert!(
        app.frame(3 * FRAME).is_none(),
        "starting a dead ticker does nothing"
    );

    let (mut app, t) = app_with(|| ticker(|_| panic!("ticker boom")));
    app.update(|| t.start());
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.frame(FRAME)));
    assert!(r.is_err(), "the panic propagates");
    assert!(!app.update(|| t.is_running()), "and stops it");
    assert!(app.frame(2 * FRAME).is_none());
}

#[test]
fn spring_step_matches_the_animated_spring() {
    let (mut app, target, a) = spring_app(SpringConfig::SNAPPY);
    app.update(|| target.set(100.0));
    let values: Vec<f32> = (1..=5)
        .map(|i| {
            app.frame(i * FRAME);
            value(&mut app, a)
        })
        .collect();
    // The animated spring stepped 0, then 16 ms × 4 from 0 towards 100.
    let (mut d, mut v) = (-100.0_f32, 0.0_f32);
    for (i, &shown) in values.iter().enumerate().skip(1) {
        (d, v) = SpringConfig::SNAPPY.step(d, v, 16.0);
        assert!(
            (100.0 + d - shown).abs() < 1e-3,
            "frame {i}: {} vs {shown}",
            100.0 + d
        );
    }
    assert!(v > 0.0);
    assert_eq!(
        SpringConfig::SNAPPY.step(f32::NAN, f32::INFINITY, -5.0),
        (0.0, 0.0)
    );
    assert!(SpringConfig::is_settled(0.005, -0.005));
    assert!(!SpringConfig::is_settled(0.02, 0.0));
    // ω is the clamped one the spring uses.
    assert!((SpringConfig::SNAPPY.angular_frequency() - 700.0_f32.sqrt()).abs() < 1e-4);
    let soft = SpringConfig {
        stiffness: 1.0,
        damping_ratio: 1.0,
    };
    assert_eq!(soft.angular_frequency(), 5.0, "stiffness clamped to 25");
}

// ---- the first frame after idle (O-M23) ----

#[test]
fn event_started_spring_moves_on_its_first_frame() {
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let s = slot.clone();
    let mut app = tap_app(move || {
        if let Some(target) = s.get() {
            target.set(100.0);
        }
    });
    let (target, sprung, tweened) = app.update(|| {
        let target = signal(0.0_f32);
        let sprung = spring(move || target.get(), SpringConfig::SNAPPY);
        let tweened = tween(
            move || target.get(),
            Tween {
                duration_ms: 160.0,
                easing: Easing::Linear,
            },
        );
        (target, sprung, tweened)
    });
    slot.set(Some(target));
    tap(&mut app, 100 * MS, 105 * MS);
    assert!(app.update(|| sprung.is_running() && tweened.is_running()));
    app.frame(121 * MS).expect("moving");
    // Both count from the Up at 105 ms, as a ticker started there does: 16 ms on.
    let (d, _) = SpringConfig::SNAPPY.step(-100.0, 0.0, 16.0);
    assert!((value(&mut app, sprung) - (100.0 + d)).abs() < 1e-3);
    assert!((value(&mut app, tweened) - 10.0).abs() < 1e-3);
}

#[test]
fn tween_started_in_a_frame_moves_on_the_next_one() {
    let (mut app, anim) = app_with(|| {
        let target = signal(0.0_f32);
        let anim = tween(
            move || target.get(),
            Tween {
                duration_ms: 160.0,
                easing: Easing::Linear,
            },
        );
        // Fires in the frame at 10 ms, after that frame stepped the (idle) animations.
        after(10.0, move || target.set(100.0));
        anim
    });
    assert!(wants_next(app.frame(10 * MS)));
    assert_eq!(value(&mut app, anim), 0.0);
    app.frame(26 * MS).expect("moving");
    assert!(
        (value(&mut app, anim) - 10.0).abs() < 1e-3,
        "16 ms of 160: {}",
        value(&mut app, anim)
    );
}

/// A motion that code ends (a snap, or its scope going) is over for the clock too: the next one
/// counts from its own start, not from the last frame of the one before.
#[test]
fn an_ended_animation_leaves_no_step_base() {
    let (mut app, (target, anim, scope)) = app_with(|| {
        let target = signal(0.0_f32);
        let anim = tween(move || target.get(), Tween::new(100.0, Easing::Linear));
        let scope = create_scope(None);
        scope.run(|| tween(move || target.get(), Tween::new(100.0, Easing::Linear)));
        (target, anim, scope)
    });
    app.update(|| target.set(10.0));
    app.frame(FRAME);
    app.frame(2 * FRAME);
    app.update(|| {
        anim.snap_to_target();
        scope.dispose();
    });
    // No frame is asked for, so none comes before the next motion starts.
    app.update(|| target.set(0.0));
    app.frame(100 * FRAME);
    assert_eq!(value(&mut app, anim), 10.0, "the first frame steps by 0");
    app.frame(101 * FRAME);
    assert!((value(&mut app, anim) - 8.4).abs() < 1e-4);
}

/// The same for one an event starts: it counts from the event, as one after a rest does.
#[test]
fn a_tap_after_a_snap_starts_at_the_tap() {
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let s = slot.clone();
    let mut app = tap_app(move || {
        if let Some(target) = s.get() {
            target.set(0.0);
        }
    });
    let (target, anim) = app.update(|| {
        let target = signal(0.0_f32);
        let linear = Tween::new(160.0, Easing::Linear);
        (target, tween(move || target.get(), linear))
    });
    slot.set(Some(target));
    app.update(|| target.set(100.0));
    app.frame(FRAME);
    app.frame(2 * FRAME);
    app.update(|| anim.snap_to_target());
    tap(&mut app, 1_000 * MS, 1_005 * MS);
    app.frame(1_021 * MS);
    // 16 ms of 160 after the Up, and not the 64 ms a frame moves at most.
    assert!((value(&mut app, anim) - 90.0).abs() < 1e-3);
}

#[test]
fn a_running_animation_keeps_its_step_base() {
    // A second animation started while one runs does not reset the first one's frame base.
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let s = slot.clone();
    let mut app = tap_app(move || {
        if let Some(target) = s.get() {
            target.set(100.0);
        }
    });
    let linear = Tween {
        duration_ms: 160.0,
        easing: Easing::Linear,
    };
    let (first, second, a) = app.update(|| {
        let first = signal(0.0_f32);
        let second = signal(0.0_f32);
        (first, second, tween(move || first.get(), linear))
    });
    let b = app.update(|| tween(move || second.get(), linear));
    app.update(|| first.set(100.0));
    app.frame(16 * MS);
    app.frame(32 * MS);
    assert!(
        (value(&mut app, a) - 10.0).abs() < 1e-3,
        "first frame steps 0"
    );
    slot.set(Some(second));
    tap(&mut app, 40 * MS, 41 * MS);
    app.frame(48 * MS);
    assert!((value(&mut app, a) - 20.0).abs() < 1e-3);
    assert!(
        (value(&mut app, b) - 10.0).abs() < 1e-3,
        "the second counts from the base too: {}",
        value(&mut app, b)
    );
}

// ---- what calls create (O-I9) ----

#[test]
fn ticker_calls_do_not_pile_up_what_they_create() {
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let m = made.clone();
    let (mut app, t) = app_with(move || {
        ticker(move |_| {
            m.set(Some(signal(0)));
            true
        })
    });
    app.update(|| t.start());
    app.frame(FRAME);
    let live = app.live_reactive_nodes();
    let first = made.get().expect("called");
    for i in 2..=200 {
        app.frame(i * FRAME);
    }
    assert_eq!(app.live_reactive_nodes(), live, "flat across 200 calls");
    let last = made.get().expect("called");
    assert!(
        !app.update(|| first.is_alive()),
        "the first call's signal went"
    );
    assert!(
        app.update(|| last.is_alive()),
        "the last call's lives until the next call"
    );
}

#[test]
fn a_timer_set_by_a_handler_outlives_the_next_call() {
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let mut app = tap_app(move || {
        let f = f.clone();
        after(100.0, move || f.set(f.get() + 1));
    });
    tap(&mut app, 100 * MS, 105 * MS);
    tap(&mut app, 120 * MS, 125 * MS);
    assert_eq!(app.next_deadline_ns(), Some(205 * MS));
    app.frame(205 * MS);
    assert_eq!(
        fired.get(),
        1,
        "the first tap's timer survived the second tap"
    );
    app.frame(225 * MS);
    assert_eq!(fired.get(), 2);
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn a_ticker_call_keeps_the_timers_it_sets() {
    let fired = Rc::new(Cell::new(0));
    let f = fired.clone();
    let (mut app, t) = app_with(move || {
        let f = f.clone();
        ticker(move |_| {
            let f = f.clone();
            after(100.0, move || f.set(f.get() + 1));
            true
        })
    });
    app.update(|| t.start());
    app.frame(FRAME);
    app.frame(2 * FRAME);
    app.update(|| t.stop());
    app.frame(FRAME + 100 * MS);
    app.frame(2 * FRAME + 100 * MS);
    assert_eq!(fired.get(), 2, "both calls' timers fired");
}

#[test]
fn a_timer_set_by_a_ticker_made_in_a_handler_call_goes_with_that_call() {
    // The tap makes a ticker (in its call scope); the ticker's call sets a timer. The timer
    // belongs one level up from the ticker's call, which is the tap's call: the next tap ends
    // it, together with the ticker.
    let fired = Rc::new(Cell::new(0));
    let taps = Rc::new(Cell::new(0));
    let (f, n) = (fired.clone(), taps.clone());
    let mut app = tap_app(move || {
        n.set(n.get() + 1);
        if n.get() > 1 {
            return;
        }
        let f = f.clone();
        ticker(move |_| {
            let f = f.clone();
            after(100.0, move || f.set(f.get() + 1));
            false
        })
        .start();
    });
    tap(&mut app, 100 * MS, 105 * MS);
    app.frame(116 * MS);
    assert_eq!(
        app.next_deadline_ns(),
        Some(216 * MS),
        "the ticker set its timer"
    );
    tap(&mut app, 150 * MS, 155 * MS);
    app.frame(216 * MS);
    app.frame(300 * MS);
    assert_eq!(
        fired.get(),
        0,
        "the second tap ended the first tap's call, timer and all"
    );
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn a_timer_from_a_call_reaches_that_calls_handles_with_try_set() {
    // A timer outlives the call that set it, but what the call created goes at the next call:
    // written with `try_set`, the first tap's timer does nothing once the second tap came.
    let seen: Rc<RefCell<Vec<Option<()>>>> = Rc::default();
    let s = seen.clone();
    let mut app = tap_app(move || {
        let made = signal(0u32);
        let s = s.clone();
        after(100.0, move || s.borrow_mut().push(made.try_set(1)));
    });
    tap(&mut app, 100 * MS, 105 * MS);
    tap(&mut app, 200 * MS, 205 * MS);
    app.frame(205 * MS);
    app.frame(305 * MS);
    assert_eq!(
        *seen.borrow(),
        [None, Some(())],
        "the first call's signal went with the second tap; the second's is alive"
    );
}

/// Fix round 3 (Task 6): a ticker that sleeps between calls (a stepped animation) is called
/// at its interval, not every frame: the frame of each call is drawn (with nothing else
/// changed); between calls it asks for no frame, and the app reports its wake time as the
/// next deadline. `start` does not wake it early; returning false stops it, and `stop` drops
/// the wake time with it.
#[test]
fn a_sleeping_ticker_runs_at_its_interval_not_every_frame() {
    let calls: Rc<RefCell<Vec<(i64, f32)>>> = Rc::default();
    let c = calls.clone();
    let made: Rc<Cell<Option<Ticker>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let now = frame_time();
        let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
        let s = slot.clone();
        let t = ticker(move |dt| {
            c.borrow_mut().push((now.get_untracked(), dt));
            if let Some(t) = s.get() {
                t.sleep(125.0);
            }
            c.borrow().len() < 9
        });
        slot.set(Some(t));
        m.set(Some(t));
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    let t = made.get().expect("built");
    app.update(|| t.start());
    // Frames offered at 120 Hz over a second: called (and drawn) at 0, 125, 250 … ms.
    let frame_120 = 8_333_333;
    let mut drawn = 0;
    let mut ns = 0;
    while ns < 1_000 * MS {
        ns += frame_120;
        if let Some(f) = app.frame(ns) {
            drawn += 1;
            assert!(!f.wants_next, "asleep: no frame wanted at {ns}");
            let last = calls.borrow().last().expect("called").0;
            assert_eq!(last, ns, "drawn only for a call");
            if app.update(|| t.is_running()) {
                assert_eq!(
                    app.next_deadline_ns(),
                    Some(last + 125 * MS),
                    "its wake time"
                );
            }
        }
    }
    let at: Vec<i64> = calls.borrow().iter().map(|(t, _)| t / MS).collect();
    assert_eq!(drawn, at.len(), "a frame only for a call");
    assert!((8..=9).contains(&at.len()), "{at:?}");
    for pair in at.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (125..=134).contains(&gap),
            "the interval, or the first frame after it: {at:?}"
        );
    }
    // `dt` is the time since the last call, capped at 64 ms as always.
    assert!(calls.borrow()[1..].iter().all(|(_, dt)| *dt == 64.0));
    // The ninth call returned false (or comes next and does): then it stops, with nothing
    // left to wake for.
    if let Some(wake) = app.next_deadline_ns() {
        // `start` while it runs (asleep) changes nothing.
        app.update(|| t.start());
        assert!(app.frame(wake - MS).is_none(), "still asleep");
        // The last call stops it: a ticker that does not go on draws no frame.
        assert!(app.frame(wake).is_none());
        ns = wake;
    }
    assert_eq!(calls.borrow().len(), 9);
    assert!(!app.update(|| t.is_running()));
    assert_eq!(app.next_deadline_ns(), None);
    assert!(app.frame(ns + 200 * MS).is_none());

    // `stop` while asleep: no wake left.
    calls.borrow_mut().clear();
    app.update(|| t.start());
    assert!(app.frame(ns + 300 * MS).is_some());
    assert!(app.next_deadline_ns().is_some());
    app.update(|| t.stop());
    assert_eq!(app.next_deadline_ns(), None);
    assert!(app.frame(ns + 500 * MS).is_none());
    // A bad interval sleeps not at all: the next frame calls it.
    app.update(|| t.start());
    assert!(app.frame(ns + 600 * MS).is_some());
    let n = calls.borrow().len();
    app.update(|| t.sleep(f32::NAN));
    assert!(app.frame(ns + 601 * MS).is_some());
    assert_eq!(calls.borrow().len(), n + 1);
}

/// Fix round 4 (Task 6): a frame whose ticker panicked, while another ticker ran and went on
/// to sleep, leaves nothing behind that would draw the next frame with nothing changed.
#[test]
fn a_panicking_ticker_leaves_no_frame_to_draw_after_it() {
    let boom = Rc::new(Cell::new(true));
    let b = boom.clone();
    let made: Rc<Cell<Option<(Ticker, Ticker)>>> = Rc::default();
    let m = made.clone();
    let (mut app, ()) = app_with(move || {
        let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
        let s = slot.clone();
        let sleeper = ticker(move |_| {
            if let Some(t) = s.get() {
                t.sleep(10_000.0);
            }
            true
        });
        slot.set(Some(sleeper));
        let bomb = ticker(move |_| {
            assert!(!b.replace(false), "ticker boom");
            false
        });
        m.set(Some((sleeper, bomb)));
    });
    let (sleeper, bomb) = made.get().expect("built");
    app.update(|| {
        sleeper.start();
        bomb.start();
    });
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.frame(FRAME)));
    assert!(r.is_err(), "the panic propagates");
    assert!(!boom.get());
    assert!(
        app.frame(2 * FRAME).is_none(),
        "nothing changed and the sleeper sleeps: no frame"
    );
}

/// A ticker that sleeps `delay` ms (read at each call) after every call, counting its calls.
/// Built in a scope of its own, returned so a test can dispose of it.
struct Sleeper {
    ticker: Ticker,
    calls: Rc<Cell<u32>>,
    delay: Rc<Cell<f32>>,
    scope: crate::Scope,
}

fn sleeper() -> Sleeper {
    let calls = Rc::new(Cell::new(0));
    let delay = Rc::new(Cell::new(100.0_f32));
    let scope = create_scope(None);
    let (c, d) = (calls.clone(), delay.clone());
    let ticker = scope.run(|| {
        let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
        let s = slot.clone();
        let t = ticker(move |_| {
            c.set(c.get() + 1);
            if let Some(t) = s.get() {
                t.sleep(d.get());
            }
            true
        });
        slot.set(Some(t));
        t
    });
    Sleeper {
        ticker,
        calls,
        delay,
        scope,
    }
}

/// An app with two sleepers, each started and called once in a frame at 1 s.
fn sleepers() -> (App, [Sleeper; 2]) {
    let (mut app, made) = app_with(|| [sleeper(), sleeper()]);
    app.update(|| {
        for s in &made {
            s.ticker.start();
        }
    });
    assert!(app.frame(1_000 * MS).is_some(), "both called and drawn");
    (app, made)
}

/// Fix round 4: the sleeping ticker's edges.
#[test]
fn sleeping_tickers_wake_at_the_earliest_deadline_and_replace_sleeps() {
    let (mut app, [a, b]) = sleepers();
    // Both slept 100 ms from 1 s; make b sleep 300 ms instead (a later sleep replaces).
    app.frame(1_000 * MS);
    b.delay.set(300.0);
    app.update(|| a.ticker.sleep(50.0));
    // Outside a frame it counts from the next frame (as `after`): due now, for that frame.
    assert_eq!(app.next_deadline_ns(), Some(1_000 * MS));
    assert!(
        app.frame(1_010 * MS).is_none(),
        "the frame to count from draws nothing"
    );
    assert_eq!(
        app.next_deadline_ns(),
        Some(1_060 * MS),
        "a: 50 ms from that frame"
    );
    assert!(app.frame(1_060 * MS).is_some());
    assert_eq!(a.calls.get(), 2);
    assert_eq!(b.calls.get(), 1);
    // b still sleeps till 1.1 s: the earliest of the two.
    assert_eq!(app.next_deadline_ns(), Some(1_100 * MS));
    app.frame(1_100 * MS);
    assert_eq!(b.calls.get(), 2, "b woke at its own time");
    assert_eq!(
        app.next_deadline_ns(),
        Some(1_160 * MS),
        "a again, 100 ms on"
    );
}

#[test]
fn a_sleep_outside_a_frame_counts_from_the_next_frame_not_an_old_one() {
    let (mut app, [a, b]) = sleepers();
    app.update(|| b.ticker.stop());
    // Idle for ten minutes: the last time the app saw is old.
    let later = 600_000 * MS;
    app.update(|| a.ticker.sleep(200.0));
    assert!(app.frame(later).is_none(), "a frame to count from");
    assert_eq!(
        app.next_deadline_ns(),
        Some(later + 200 * MS),
        "200 ms from that frame"
    );
    assert!(app.frame(later + 100 * MS).is_none(), "not due yet");
    assert_eq!(a.calls.get(), 1);
    assert!(app.frame(later + 200 * MS).is_some());
    assert_eq!(a.calls.get(), 2);
}

#[test]
fn a_sleeping_ticker_disposed_leaves_no_deadline() {
    let (mut app, [a, b]) = sleepers();
    app.update(|| b.scope.dispose());
    assert_eq!(app.next_deadline_ns(), Some(1_100 * MS), "a's");
    app.update(|| a.scope.dispose());
    assert_eq!(app.next_deadline_ns(), None, "no stale deadline");
    assert!(app.frame(1_100 * MS).is_none(), "and no frame");
}

#[test]
fn ticker_wake_due_counts_tickers_not_timers() {
    let (mut app, [a, b]) = sleepers();
    app.update(|| b.ticker.stop());
    assert!(!app.ticker_wake_due(1_099 * MS), "a wakes at 1.1 s");
    assert!(app.ticker_wake_due(1_100 * MS));
    assert!(app.ticker_wake_due(2_000 * MS), "and stays due");
    // A timer due before the wake is a deadline, not a ticker's wake.
    app.update(|| {
        after(50.0, || {});
    });
    app.frame(1_010 * MS);
    assert_eq!(app.next_deadline_ns(), Some(1_060 * MS), "the timer's");
    assert!(!app.ticker_wake_due(1_060 * MS), "no ticker is due then");
    // A sleep set outside a frame is due at once, as `next_deadline_ns` reports it.
    app.update(|| a.ticker.sleep(500.0));
    assert!(app.ticker_wake_due(1_010 * MS));
    app.update(|| a.ticker.stop());
    assert!(!app.ticker_wake_due(i64::MAX), "no ticker sleeps");
}

#[test]
fn a_clock_reset_moves_a_wake_time_back() {
    let (mut app, [a, b]) = sleepers();
    app.update(|| b.ticker.stop());
    // A frame 20 s back: a clock reset. The 100 ms left move back with it.
    let _ = a;
    assert!(app.frame(1_000 * MS - 20_000 * MS + 10 * MS).is_none());
    assert_eq!(
        app.next_deadline_ns(),
        Some(1_100 * MS - 20_000 * MS + 10 * MS),
        "the same 90 ms left"
    );
}

#[test]
fn sleep_on_a_stopped_ticker_or_with_odd_delays() {
    let (mut app, [a, b]) = sleepers();
    // On a stopped ticker: nothing.
    app.update(|| b.ticker.stop());
    app.update(|| b.ticker.sleep(10.0));
    assert!(!app.update(|| b.ticker.is_running()));
    assert_eq!(app.next_deadline_ns(), Some(1_100 * MS), "only a's");
    // Infinite and huge delays saturate; no panic, no overflow.
    for huge in [f32::INFINITY, f32::MAX, 1e30] {
        a.delay.set(huge);
        app.update(|| a.ticker.sleep(huge));
        assert!(app.frame(1_200 * MS).is_none());
        assert_eq!(app.next_deadline_ns(), Some(i64::MAX), "{huge}");
    }
    // Negative and NaN: due at once (the next frame calls it).
    for odd in [-5.0, f32::NAN, f32::NEG_INFINITY] {
        let before = a.calls.get();
        a.delay.set(10_000.0);
        app.update(|| a.ticker.sleep(odd));
        assert!(app.frame(1_300 * MS).is_some(), "{odd}: called");
        assert_eq!(a.calls.get(), before + 1, "{odd}");
    }
}

#[test]
fn spring_and_tween_configs_come_from_constructors() {
    // The structs are `#[non_exhaustive]`: outside this crate `new` is the way to build one.
    const GENTLE: SpringConfig = SpringConfig::new(300.0, 0.85);
    assert_eq!(GENTLE, SpringConfig::GENTLE);
    let config = SpringConfig::new(f32::NAN, -1.0);
    assert_eq!(
        (config.stiffness.is_nan(), config.damping_ratio),
        (true, -1.0),
        "kept as given; sanitised only when used"
    );
    assert_eq!(
        config.angular_frequency(),
        SpringConfig::SNAPPY.angular_frequency()
    );
    const FADE: Tween = Tween::new(200.0, Easing::EaseOut);
    assert_eq!((FADE.duration_ms, FADE.easing), (200.0, Easing::EaseOut));
}

/// A ticker that, at each call, sleeps until the absolute time in `wake` (read at the call),
/// counting its calls.
fn waking_at(wake: Rc<Cell<i64>>, calls: Rc<Cell<u32>>) -> Ticker {
    let slot: Rc<Cell<Option<Ticker>>> = Rc::default();
    let s = slot.clone();
    let t = ticker(move |_| {
        calls.set(calls.get() + 1);
        if let Some(t) = s.get() {
            t.sleep_until(wake.get());
        }
        true
    });
    slot.set(Some(t));
    t
}

/// O-24: `sleep_until` wakes at the exact nanosecond given, where a delay in f32 ms would
/// round by a few ns at a large frame time.
#[test]
fn sleep_until_wakes_at_the_exact_time() {
    let wake = Rc::new(Cell::new(1_333_333_333_i64));
    let calls = Rc::new(Cell::new(0));
    let (w, c) = (wake.clone(), calls.clone());
    let (mut app, t) = app_with(move || waking_at(w, c));
    app.update(|| t.start());
    assert!(app.frame(1_000_000_007).is_some(), "called and drawn");
    assert_eq!(calls.get(), 1);
    assert_eq!(
        app.next_deadline_ns(),
        Some(1_333_333_333),
        "the exact wake time"
    );
    assert!(
        app.frame(1_333_333_332).is_none(),
        "one ns early: still asleep"
    );
    assert_eq!(calls.get(), 1);
    wake.set(1_666_666_666);
    assert!(app.frame(1_333_333_333).is_some(), "woken at its time");
    assert_eq!(calls.get(), 2);
    assert_eq!(app.next_deadline_ns(), Some(1_666_666_666));
}

/// O-24: outside a frame the wake time is already absolute: it does not count from the next
/// frame as `sleep` does. A time already past wakes it at the next frame. Stopped, it does
/// nothing.
#[test]
fn sleep_until_outside_a_frame_keeps_its_time() {
    let wake = Rc::new(Cell::new(i64::MAX));
    let calls = Rc::new(Cell::new(0));
    let (w, c) = (wake.clone(), calls.clone());
    let (mut app, t) = app_with(move || waking_at(w, c));
    app.update(|| t.start());
    assert!(app.frame(FRAME).is_some());
    app.update(|| t.sleep_until(500 * MS));
    assert_eq!(
        app.next_deadline_ns(),
        Some(500 * MS),
        "not counted from a frame"
    );
    assert!(app.frame(499 * MS).is_none(), "asleep");
    assert!(app.frame(500 * MS).is_some(), "woken at its time");
    assert_eq!(calls.get(), 2);
    app.update(|| t.sleep_until(0));
    assert!(
        app.frame(501 * MS).is_some(),
        "a past time: the next frame calls it"
    );
    assert_eq!(calls.get(), 3);
    app.update(|| {
        t.stop();
        t.sleep_until(900 * MS);
    });
    assert_eq!(app.next_deadline_ns(), None, "stopped: no wake time");
    assert!(!app.update(|| t.is_running()));
}
