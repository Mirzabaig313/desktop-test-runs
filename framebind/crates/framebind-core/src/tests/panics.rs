//! Several panics in one call (AGENTS.md guidelines 53 and 56): the first is re-raised, and a
//! later one's payload, even one whose `Drop` panics, is dropped without a second unwind, at
//! each place the app catches user code: the `on_down` handlers, the arena's actions, the two
//! tap handlers, the tickers, and the flush after a pointer event.

use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

use super::{down, painter, placed, up};
use crate::test_support::Bomb;
use crate::{App, BuildCx, ElementId, effect, signal};

/// A 100 × 100 dp box at the origin holding a box of the same size, drawn; `wire` gets the
/// outer and the inner box.
fn nested_app(wire: impl FnOnce(&mut BuildCx, ElementId, ElementId) + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let outer = cx.element();
            cx.bind_layout(outer, || placed(0.0, 0.0, 100.0, 100.0));
            let inner = cx.element();
            cx.bind_layout(inner, || placed(0.0, 0.0, 100.0, 100.0));
            cx.set_children(outer, &[inner]);
            wire(cx, outer, inner);
            outer
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    app
}

/// The text of the panic `run` re-raised.
fn re_raised(run: impl FnOnce()) -> &'static str {
    let payload = catch_unwind(AssertUnwindSafe(run)).expect_err("a panic is re-raised");
    payload
        .downcast_ref::<&str>()
        .copied()
        .expect("a text payload, not the bomb")
}

#[test]
fn a_second_on_down_panic_whose_payload_panics_on_drop_leaves_the_first() {
    let mut app = nested_app(|cx, outer, inner| {
        cx.on_down(inner, || panic!("first"));
        cx.on_down(outer, || panic_any(Bomb::new()));
    });
    assert_eq!(
        re_raised(|| {
            app.pointer(down(0, 50.0, 50.0));
        }),
        "first"
    );
}

#[test]
fn an_on_down_panic_wins_over_a_press_panic_of_the_same_event() {
    let mut app = nested_app(|cx, _, inner| {
        cx.on_down(inner, || panic!("first"));
        cx.on_press_change(inner, |_| panic_any(Bomb::new()));
    });
    assert_eq!(
        re_raised(|| {
            app.pointer(down(0, 50.0, 50.0));
        }),
        "first"
    );
}

#[test]
fn an_on_down_panic_whose_payload_panics_on_drop_survives_a_press_panic() {
    let mut app = nested_app(|cx, _, inner| {
        cx.on_down(inner, || panic_any(Bomb::new()));
        cx.on_press_change(inner, |_| panic!("the press panics"));
    });
    // Dropped while the press's panic unwinds, the payload would abort the process.
    let payload = catch_unwind(AssertUnwindSafe(|| app.pointer(down(0, 50.0, 50.0))))
        .expect_err("a panic is re-raised");
    assert!(payload.is::<Bomb>(), "the first panic");
    std::mem::forget(payload);
}

#[test]
fn a_second_arena_action_panic_whose_payload_panics_on_drop_leaves_the_first() {
    let mut app = nested_app(|cx, _, inner| {
        cx.on_press_change(inner, |pressed| {
            if !pressed {
                panic!("first");
            }
        });
        cx.on_tap(inner, || panic_any(Bomb::new()));
    });
    app.pointer(down(0, 50.0, 50.0));
    assert_eq!(
        re_raised(|| {
            app.pointer(up(0, 50.0, 50.0));
        }),
        "first"
    );
}

#[test]
fn a_second_tap_handler_panic_whose_payload_panics_on_drop_leaves_the_first() {
    let mut app = nested_app(|cx, _, inner| {
        cx.on_tap(inner, || panic!("first"));
        cx.on_tap_at(inner, |_, _| panic_any(Bomb::new()));
    });
    app.pointer(down(0, 50.0, 50.0));
    assert_eq!(
        re_raised(|| {
            app.pointer(up(0, 50.0, 50.0));
        }),
        "first"
    );
}

#[test]
fn a_second_ticker_panic_whose_payload_panics_on_drop_leaves_the_first() {
    let mut app = nested_app(|_, _, _| {});
    app.update(|| {
        crate::ticker(|_| panic!("first")).start();
        crate::ticker(|_| panic_any(Bomb::new())).start();
    });
    assert_eq!(
        re_raised(|| {
            app.frame(16_000_000);
        }),
        "first"
    );
}

#[test]
fn a_pointer_handler_panic_is_re_raised_after_the_flush() {
    let effect_runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let runs = effect_runs.clone();
    let mut app = nested_app(move |cx, _, inner| {
        let pressed = signal(false);
        effect(move || {
            if pressed.get() {
                runs.set(runs.get() + 1);
            }
        });
        cx.on_down(inner, || panic!("first"));
        cx.on_press_change(inner, move |is_pressed| pressed.set(is_pressed));
    });
    assert_eq!(
        re_raised(|| {
            app.pointer(down(0, 50.0, 50.0));
        }),
        "first"
    );
    assert_eq!(
        effect_runs.get(),
        1,
        "the effect the press woke ran before the panic went on"
    );
}

#[test]
fn a_second_effect_panic_whose_payload_panics_on_drop_leaves_the_first() {
    let mut app = App::new(painter(), || |cx: &mut BuildCx| cx.element());
    let written = app.update(|| {
        let written = signal(0);
        effect(move || {
            if written.get() != 0 {
                panic!("first");
            }
        });
        effect(move || {
            if written.get() != 0 {
                panic_any(Bomb::new());
            }
        });
        written
    });
    assert_eq!(re_raised(|| app.update(|| written.set(1))), "first");
}

/// An app whose root effect counts the writes to `written`, for the frame-panic tests.
fn counting_app() -> (App, crate::Signal<u32>, std::rc::Rc<std::cell::Cell<u32>>) {
    let mut app = nested_app(|_, _, _| {});
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = runs.clone();
    let written = app.update(|| {
        let written = signal(0_u32);
        effect(move || {
            if written.get() != 0 {
                seen.set(seen.get() + 1);
            }
        });
        written
    });
    (app, written, runs)
}

#[test]
fn a_ticker_panic_is_re_raised_after_the_flush_and_stops_only_that_ticker() {
    let (mut app, written, runs) = counting_app();
    let panicked = std::rc::Rc::new(std::cell::Cell::new(0));
    let calls = panicked.clone();
    app.update(|| {
        crate::ticker(move |_| {
            written.update(|n| *n += 1);
            true
        })
        .start();
        crate::ticker(move |_| {
            calls.set(calls.get() + 1);
            panic!("first")
        })
        .start();
    });
    assert_eq!(re_raised(|| drop(app.frame(16_000_000))), "first");
    assert_eq!(
        runs.get(),
        1,
        "the other ticker's effect ran before the panic went on"
    );
    assert!(app.frame(32_000_000).is_some(), "the next frame draws");
    assert_eq!(runs.get(), 2);
    assert_eq!(panicked.get(), 1, "the panicking ticker stays stopped");
}

#[test]
fn a_timer_panic_is_re_raised_after_the_tickers_ran_and_the_flush() {
    let (mut app, written, runs) = counting_app();
    let later = std::rc::Rc::new(std::cell::Cell::new(false));
    let fired = later.clone();
    app.update(|| {
        crate::after(0.0, || panic!("first"));
        crate::after(0.0, move || fired.set(true));
        crate::ticker(move |_| {
            written.update(|n| *n += 1);
            false
        })
        .start();
    });
    assert_eq!(re_raised(|| drop(app.frame(16_000_000))), "first");
    assert!(later.get(), "the other due timer fired in the same frame");
    assert_eq!(runs.get(), 1, "the ticker ran and its effect was flushed");
    // Each timer fired once: the next frame finds none due, and nothing panics again.
    drop(app.frame(32_000_000));
    assert_eq!(
        runs.get(),
        1,
        "the ticker that returned false stays stopped"
    );
}

#[test]
fn a_long_press_handler_panic_in_a_frame_is_re_raised_after_the_flush() {
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = runs.clone();
    let mut app = nested_app(move |cx, _, inner| {
        let pressed = signal(0_u32);
        effect(move || {
            if pressed.get() != 0 {
                seen.set(seen.get() + 1);
            }
        });
        cx.on_long_press(inner, move || pressed.set(1));
        cx.on_long_press_at(inner, |_, _| panic!("first"));
    });
    app.pointer(down(0, 50.0, 50.0));
    let mut panicked = None;
    for step in 1..=40_i64 {
        let ran = catch_unwind(AssertUnwindSafe(|| drop(app.frame(step * 16_000_000))));
        if let Err(payload) = ran {
            panicked = Some(payload);
            break;
        }
    }
    let payload = panicked.expect("the long press fired and its handler panicked");
    assert_eq!(payload.downcast_ref::<&str>().copied(), Some("first"));
    assert_eq!(
        runs.get(),
        1,
        "the effect the first long-press handler woke ran before the panic went on"
    );
}

/// Two gesture timers fire in one frame (a press under a scroll container: its press delay,
/// then its long press), and the first one's handler panics: the second still reaches the
/// arena and runs, then the first panic goes on.
#[test]
fn gesture_timer_panic_leaves_other_fired_timers_running() {
    let long = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let seen = long.clone();
    let mut app = nested_app(move |cx, outer, inner| {
        cx.set_scrollable(outer, true);
        cx.on_press_change(inner, |down| {
            if down {
                panic!("first");
            }
        });
        cx.on_long_press(inner, move || seen.set(seen.get() + 1));
    });
    app.pointer(down(0, 50.0, 50.0));
    // One frame past both delays: the press delay and the long press fire in it.
    let text = re_raised(|| drop(app.frame(2_000_000_000)));
    assert_eq!(text, "first");
    assert_eq!(
        long.get(),
        1,
        "the long press ran after the press handler's panic"
    );
}

/// A value's `on_value` panics while `App::frame` delivers: the frame's other steps still run
/// (a due timer fires), then the delivery's panic goes on.
#[test]
fn a_delivery_panic_in_a_frame_leaves_the_frames_timers_to_run() {
    let fired = std::rc::Rc::new(std::cell::Cell::new(false));
    let f = fired.clone();
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let tx = crate::ui_channel(|_: u8| panic!("first"));
        *m.borrow_mut() = Some(tx);
        crate::after(10.0, move || f.set(true));
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    let tx = made.borrow_mut().take().expect("built");
    tx.send(1).expect("room");
    let text = re_raised(|| drop(app.frame(20_000_000)));
    assert_eq!(text, "first");
    assert!(fired.get(), "the due timer fired in the same frame");
}

/// A timer callback that panics keeps its call scope as any call does: the scope goes when
/// the owner's next timer fires (its cleanup runs then), not during the unwind.
#[test]
fn a_panicking_timer_callback_keeps_its_call_scope_until_the_next_timer() {
    let log: std::rc::Rc<std::cell::RefCell<Vec<&str>>> = std::rc::Rc::default();
    let (l1, l2) = (log.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        crate::after(10.0, move || {
            crate::on_cleanup(move || l1.borrow_mut().push("cleanup"));
            panic!("first");
        });
        crate::after(30.0, move || l2.borrow_mut().push("second"));
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    assert_eq!(re_raised(|| drop(app.frame(20_000_000))), "first");
    assert!(
        log.borrow().is_empty(),
        "the panicking call's scope is kept"
    );
    drop(app.frame(40_000_000));
    assert_eq!(*log.borrow(), ["cleanup", "second"]);
}
