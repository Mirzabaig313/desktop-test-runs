//! Mouse buttons: what a press of each one does to an element and to the app, and what two
//! buttons down at once do to each other, checked through `App` and its handlers.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::{
    BackLog, CARD, FRAME_NS, Log, back_target, down, entries, filled, logging, mv, note, painter,
    placed, slot, take, up,
};
use crate::{
    App, Axis, BackEvent, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, PanEvent,
    PointerButton, PointerEvent, PointerKind, PointerPhase, Role, Semantics, Signal, Transform,
    after, create_scope, memo, signal,
};

/// The middle of [`target`]'s element, in dp.
const MIDDLE: (f32, f32) = (150.0, 125.0);

/// A press of `button` at (`x`, `y`) px with the mouse, whose pointer is 0 whatever the button.
fn press(app: &mut App, button: PointerButton, (x, y): (f32, f32)) -> bool {
    app.pointer(
        down(0, x, y)
            .with_kind(PointerKind::Mouse)
            .with_button(button),
    )
}

/// The release of `button` at (`x`, `y`) px.
fn release(app: &mut App, button: PointerButton, (x, y): (f32, f32)) -> bool {
    app.pointer(
        up(0, x, y)
            .with_kind(PointerKind::Mouse)
            .with_button(button),
    )
}

/// A press and release of `button` at one point.
fn click(app: &mut App, button: PointerButton, at: (f32, f32)) {
    press(app, button, at);
    release(app, button, at);
}

/// A box at (`x`, `y`) dp below its parent, `w` by `h` dp.
fn boxed(cx: &mut BuildCx, (x, y, w, h): (f32, f32, f32, f32)) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(x, y, w, h));
    cx.bind_visual(e, || filled(CARD));
    e
}

/// `e` writes "`name` secondary" to the log for each secondary click.
fn answer(cx: &mut BuildCx, e: ElementId, name: &'static str, log: &Log) {
    let log = Rc::clone(log);
    cx.on_secondary_click_at(e, move |_, _| note(&log, &format!("{name} secondary")));
}

/// A 400 by 800 dp window at `scale` px per dp, whose root holds what `build` returns, drawn
/// once.
fn window_at(
    scale: f32,
    build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static,
) -> (App, Log) {
    let log = Log::default();
    let given = Rc::clone(&log);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let children = build(cx, &given);
            cx.set_children(root, &children);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(0).expect("the first frame");
    (app, log)
}

fn window(build: impl FnOnce(&mut BuildCx, &Log) -> Vec<ElementId> + 'static) -> (App, Log) {
    window_at(1.0, build)
}

/// One element at (100, 100) dp, 100 by 50 dp, that logs its presses, taps and secondary
/// clicks as "a".
fn target() -> (App, Log) {
    window(|cx, log| {
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        logging(cx, a, "a", log);
        answer(cx, a, "a", log);
        vec![a]
    })
}

// ---- the secondary click -------------------------------------------------------------------

#[test]
fn a_secondary_click_runs_its_handler() {
    let (mut app, log) = target();
    press(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "nothing runs before the release");
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["a secondary"]);
    assert!(app.frame(FRAME_NS).is_none(), "no frame for it");
}

#[test]
fn a_secondary_click_says_where() {
    let (mut app, log) = window_at(2.0, |cx, log| {
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        let log = Rc::clone(log);
        cx.on_secondary_click_at(a, move |x, y| note(&log, &format!("{x} {y}")));
        vec![a]
    });
    press(&mut app, PointerButton::Secondary, (210.0, 210.0));
    release(&mut app, PointerButton::Secondary, (240.0, 230.0));
    assert_eq!(entries(&log), ["20 15"], "the release, in the element's dp");
}

#[test]
fn a_secondary_click_timer_counts_from_it() {
    const T: i64 = 5_000_000_000;
    let due = |button| {
        let (mut app, _) = window(|cx, _| {
            let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
            cx.on_tap(a, || {
                after(200.0, || {});
            });
            cx.on_secondary_click_at(a, |_, _| {
                after(200.0, || {});
            });
            vec![a]
        });
        let event = |e: PointerEvent| PointerEvent {
            button,
            time_ns: T,
            ..e
        };
        app.pointer(event(down(0, 150.0, 125.0)));
        app.pointer(event(up(0, 150.0, 125.0)));
        app.next_deadline_ns()
    };
    let of_a_tap = due(PointerButton::Primary);
    assert!(of_a_tap.is_some_and(|at| at > T), "{of_a_tap:?}");
    assert_eq!(due(PointerButton::Secondary), of_a_tap);
}

#[test]
fn the_nearest_secondary_click_handler_runs() {
    let (mut app, log) = window(|cx, log| {
        let row = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        answer(cx, row, "row", log);
        let plain = boxed(cx, (0.0, 0.0, 100.0, 100.0));
        logging(cx, plain, "plain", log);
        let own = boxed(cx, (100.0, 0.0, 100.0, 100.0));
        answer(cx, own, "own", log);
        cx.set_children(row, &[plain, own]);
        vec![row]
    });
    click(&mut app, PointerButton::Secondary, (50.0, 50.0));
    assert_eq!(entries(&log), ["row secondary"], "from a child with none");
    log.borrow_mut().clear();
    click(&mut app, PointerButton::Secondary, (150.0, 50.0));
    assert_eq!(entries(&log), ["own secondary"], "the child's, alone");
}

#[test]
fn a_secondary_press_never_taps() {
    let (mut app, log) = window(|cx, log| {
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        logging(cx, a, "a", log);
        for (name, at) in [("tap at", 0), ("double tap", 1), ("long press", 2)] {
            let log = Rc::clone(log);
            let f = move |_, _| note(&log, name);
            match at {
                0 => cx.on_tap_at(a, f),
                1 => cx.on_double_tap_at(a, f),
                _ => cx.on_long_press_at(a, f),
            }
        }
        let l = Rc::clone(log);
        cx.on_pan(a, Axis::Both, move |_| note(&l, "pan"));
        let l = Rc::clone(log);
        cx.on_down(a, move || {
            note(&l, "down");
            true
        });
        vec![a]
    });
    press(&mut app, PointerButton::Secondary, MIDDLE);
    // Long past a long press, then a drag: a secondary press starts neither.
    for frame in 1..60 {
        app.frame(frame * FRAME_NS);
    }
    assert_eq!(app.next_deadline_ns(), None, "no timer waits");
    app.pointer(mv(0, 250.0, 300.0));
    release(&mut app, PointerButton::Secondary, MIDDLE);
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "{:?}", entries(&log));
}

#[test]
fn a_secondary_press_keeps_the_focus() {
    let made = slot::<(Env, ElementId, ElementId)>();
    let out = Rc::clone(&made);
    let (mut app, _) = window(move |cx, _| {
        let env = cx.env();
        let a = boxed(cx, (0.0, 0.0, 100.0, 100.0));
        cx.on_tap(a, || {});
        cx.bind_semantics(a, || Semantics {
            role: Role::Button,
            focus_ring: true,
            ..Semantics::default()
        });
        let b = boxed(cx, (0.0, 200.0, 100.0, 100.0));
        cx.on_tap(b, move || env.focus.set(Some(b)));
        cx.on_down(b, move || {
            env.focus.set(Some(b));
            false
        });
        cx.on_secondary_click_at(b, |_, _| {});
        out.set(Some((env, a, b)));
        vec![a, b]
    });
    let (env, a, b) = take(&made);
    assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
    assert!(app.frame(FRAME_NS).is_some(), "the focus ring shows");
    let on_b = (50.0, 250.0);
    for (button, pressed) in [
        (PointerButton::Middle, None),
        (PointerButton::Secondary, Some(b)),
    ] {
        assert!(!press(&mut app, button, on_b), "{button:?}");
        assert!(!release(&mut app, button, on_b), "{button:?}");
        assert!(app.frame(2 * FRAME_NS).is_none(), "and the ring stays");
        let held = app.update(|| (env.focus.get_untracked(), env.press.get_untracked()));
        assert_eq!(held, (Some(a), pressed), "{button:?}");
    }

    click(&mut app, PointerButton::Primary, on_b);
    let held = app.update(|| (env.focus.get_untracked(), env.press.get_untracked()));
    assert_eq!(held, (Some(b), Some(b)), "a primary one moves both");
}

/// What a press of `button` at `at` leaves in `Env::press`, `None` when it wrote nothing.
fn pressed_by(
    app: &mut App,
    env: Env,
    button: PointerButton,
    at: (f32, f32),
) -> Option<Option<ElementId>> {
    let writes = Rc::new(Cell::new(0));
    let counted = Rc::clone(&writes);
    let scope = app.update(|| {
        let scope = create_scope(None);
        scope.run(|| {
            crate::effect(move || {
                env.press.get();
                counted.set(counted.get() + 1);
            });
        });
        scope
    });
    click(app, button, at);
    let pressed = app.update(|| env.press.get_untracked());
    app.update(|| scope.dispose());
    (writes.get() > 1).then_some(pressed)
}

#[test]
fn a_secondary_press_is_told_as_a_touchs() {
    for kind in 0..5 {
        let made = slot::<(Env, ElementId, ElementId)>();
        let out = Rc::clone(&made);
        let (mut app, log) = window(move |cx, log| {
            let row = boxed(cx, (0.0, 0.0, 400.0, 100.0));
            logging(cx, row, "row", log);
            let child = boxed(cx, (0.0, 0.0, 100.0, 100.0));
            match kind {
                0 => cx.on_tap(child, || {}),
                1 => cx.on_tap_at(child, |_, _| {}),
                2 => cx.on_double_tap_at(child, |_, _| {}),
                3 => cx.on_press_change(child, |_| {}),
                _ => cx.on_long_press(child, || {}),
            }
            let words = boxed(cx, (0.0, 0.0, 50.0, 50.0));
            cx.set_children(child, &[words]);
            cx.set_children(row, &[child]);
            out.set(Some((cx.env(), row, child)));
            vec![row]
        });
        let (env, row, child) = take(&made);
        for at in [(25.0, 25.0), (300.0, 50.0), (50.0, 700.0)] {
            log.borrow_mut().clear();
            let touched = pressed_by(&mut app, env, PointerButton::Primary, at);
            let clicked = pressed_by(&mut app, env, PointerButton::Secondary, at);
            assert_eq!(clicked, touched, "kind {kind} at {at:?}");
            // And what the touch pressed is what the gesture pressed.
            let on_row = entries(&log).contains(&"row tap".to_owned());
            assert_eq!(on_row, touched == Some(Some(row)), "kind {kind} at {at:?}");
            assert!(kind == 4 || at.0 > 25.0 || touched == Some(Some(child)));
        }
    }
}

#[test]
fn only_an_accepted_press_is_told() {
    let made = slot::<Env>();
    let out = Rc::clone(&made);
    let (mut app, _) = window(move |cx, log| {
        out.set(Some(cx.env()));
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        logging(cx, a, "a", log);
        vec![a]
    });
    let env = take(&made);
    for button in [
        PointerButton::Middle,
        PointerButton::Back,
        PointerButton::Forward,
    ] {
        assert_eq!(pressed_by(&mut app, env, button, MIDDLE), None);
    }
    let nan = (f32::NAN, 125.0);
    assert_eq!(
        pressed_by(&mut app, env, PointerButton::Secondary, nan),
        None
    );
    press(&mut app, PointerButton::Primary, MIDDLE);
    let nowhere = (50.0, 700.0);
    let during = pressed_by(&mut app, env, PointerButton::Secondary, nowhere);
    assert_eq!(during, None, "nor one during a gesture");
}

#[test]
fn a_release_on_another_element_runs_nothing() {
    let (mut app, log) = window(|cx, log| {
        let row = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        answer(cx, row, "row", log);
        let words = boxed(cx, (0.0, 0.0, 100.0, 100.0));
        cx.set_children(row, &[words]);
        let other = boxed(cx, (0.0, 200.0, 400.0, 100.0));
        answer(cx, other, "other", log);
        vec![row, other]
    });
    let (on_words, on_row, on_other) = ((50.0, 50.0), (300.0, 50.0), (50.0, 250.0));
    let nowhere = (50.0, 700.0);
    for (from, to) in [(on_row, on_other), (on_row, nowhere), (nowhere, on_row)] {
        press(&mut app, PointerButton::Secondary, from);
        release(&mut app, PointerButton::Secondary, to);
        assert!(entries(&log).is_empty(), "{from:?} to {to:?}");
    }
    press(&mut app, PointerButton::Secondary, on_words);
    release(&mut app, PointerButton::Secondary, on_row);
    assert_eq!(entries(&log), ["row secondary"], "both are on the row");
}

#[test]
fn a_removed_element_takes_no_secondary_click() {
    let made = slot::<Signal<u32>>();
    let out = Rc::clone(&made);
    let (mut app, log) = window(move |cx, log| {
        let build = signal(0_u32);
        out.set(Some(build));
        let holder = boxed(cx, (0.0, 0.0, 400.0, 400.0));
        let log = Rc::clone(log);
        cx.bind_children(holder, move |cx| {
            build.get();
            let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
            answer(cx, a, "a", &log);
            vec![a]
        });
        vec![holder]
    });
    let build = take(&made);
    press(&mut app, PointerButton::Secondary, MIDDLE);
    app.update(|| build.set(1));
    // Once before a frame paints the new element, once after.
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "the old one is gone");
    press(&mut app, PointerButton::Secondary, MIDDLE);
    app.update(|| build.set(2));
    app.frame(FRAME_NS).expect("the new element");
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "the new one was not pressed");
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["a secondary"]);
}

/// Two rows of 100 dp that log where they are clicked, in a list scrolled by the returned
/// signal (dp), whose viewport is 400 by 100 dp.
fn list() -> (App, Log, Signal<f32>) {
    let made = slot::<Signal<f32>>();
    let out = Rc::clone(&made);
    let (app, log) = window(move |cx, log| {
        let scroll = signal(0.0_f32);
        out.set(Some(scroll));
        let viewport = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        cx.bind_visual(viewport, || filled(CARD).clip(true));
        cx.bind_transform(viewport, move || Transform::translate(0.0, -scroll.get()));
        let rows = [("a", 0.0), ("b", 100.0)].map(|(name, top)| {
            let row = boxed(cx, (0.0, top, 400.0, 100.0));
            let log = Rc::clone(log);
            cx.on_secondary_click_at(row, move |x, y| note(&log, &format!("{name} {x} {y}")));
            row
        });
        cx.set_children(viewport, &rows);
        vec![viewport]
    });
    (app, log, take(&made))
}

#[test]
fn a_scrolled_row_is_clicked_where_it_is() {
    let (mut app, log, scroll) = list();
    let at = (50.0, 50.0);
    let mut now = 0;
    let mut scroll_to = |app: &mut App, to: f32| {
        now += FRAME_NS;
        app.update(|| scroll.set(to));
        app.frame(now).expect("it scrolled");
    };
    press(&mut app, PointerButton::Secondary, at);
    scroll_to(&mut app, 30.0);
    release(&mut app, PointerButton::Secondary, at);
    assert_eq!(entries(&log), ["a 50 80"], "still under the pointer");
    log.borrow_mut().clear();

    press(&mut app, PointerButton::Secondary, at);
    scroll_to(&mut app, 60.0);
    release(&mut app, PointerButton::Secondary, at);
    assert!(
        entries(&log).is_empty(),
        "another row came under it, this one beside"
    );
    click(&mut app, PointerButton::Secondary, at);
    assert_eq!(entries(&log), ["b 50 10"]);
}

#[test]
fn a_scaled_element_gets_its_own_dp() {
    let (mut app, log) = window(|cx, log| {
        let holder = boxed(cx, (0.0, 0.0, 200.0, 200.0));
        cx.bind_transform(holder, || {
            Transform::scale_about(2.0, (0.0, 0.0)).then_translate(10.0, 20.0)
        });
        let a = boxed(cx, (30.0, 30.0, 50.0, 50.0));
        let log = Rc::clone(log);
        cx.on_secondary_click_at(a, move |x, y| note(&log, &format!("{x} {y}")));
        cx.set_children(holder, &[a]);
        vec![holder]
    });
    // `a` is drawn from (70, 80), 100 dp wide.
    click(&mut app, PointerButton::Secondary, (110.0, 100.0));
    assert_eq!(entries(&log), ["20 10"]);
}

#[test]
fn a_disabled_element_takes_no_secondary_click() {
    let made = slot::<(Signal<bool>, Signal<bool>)>();
    let out = Rc::clone(&made);
    let (mut app, log) = window(move |cx, log| {
        let (enabled, disabled) = (signal(true), signal(false));
        out.set(Some((enabled, disabled)));
        let row = boxed(cx, (0.0, 0.0, 400.0, 400.0));
        answer(cx, row, "row", log);
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        answer(cx, a, "a", log);
        cx.bind_enabled(a, memo(move || enabled.get()));
        cx.bind_semantics(a, move || Semantics {
            role: Role::Button,
            disabled: disabled.get(),
            ..Semantics::default()
        });
        cx.set_children(row, &[a]);
        vec![row]
    });
    let (enabled, disabled) = take(&made);
    for (flag, off) in [(enabled, false), (disabled, true)] {
        app.update(|| flag.set(off));
        click(&mut app, PointerButton::Secondary, MIDDLE);
        assert!(entries(&log).is_empty(), "nor does the row behind it");
        app.update(|| flag.set(!off));
        press(&mut app, PointerButton::Secondary, MIDDLE);
        app.update(|| flag.set(off));
        release(&mut app, PointerButton::Secondary, MIDDLE);
        assert!(entries(&log).is_empty(), "disabled while it was held");
        press(&mut app, PointerButton::Secondary, MIDDLE);
        app.update(|| flag.set(!off));
        release(&mut app, PointerButton::Secondary, MIDDLE);
        assert_eq!(entries(&log), ["a secondary"], "the release decides");
        log.borrow_mut().clear();
    }
}

/// A row that answers at the top, and a box over the lower half that is modal while the
/// returned signal is true and holds an element that answers. Both are inside a page that
/// answers too.
fn modal_window() -> (App, Log, Signal<bool>) {
    let made = slot::<Signal<bool>>();
    let out = Rc::clone(&made);
    let (app, log) = window(move |cx, log| {
        let modal = signal(true);
        out.set(Some(modal));
        let page = boxed(cx, (0.0, 0.0, 400.0, 800.0));
        answer(cx, page, "page", log);
        let row = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        answer(cx, row, "row", log);
        let sheet = boxed(cx, (0.0, 400.0, 400.0, 400.0));
        cx.bind_semantics(sheet, move || Semantics {
            role: Role::Dialog,
            modal: modal.get(),
            ..Semantics::default()
        });
        let inside = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        answer(cx, inside, "inside", log);
        cx.set_children(sheet, &[inside]);
        cx.set_children(page, &[row, sheet]);
        vec![page]
    });
    (app, log, take(&made))
}

#[test]
fn a_secondary_click_behind_a_modal_runs_nothing() {
    let (mut app, log, modal) = modal_window();
    let (on_row, on_sheet, on_inside) = ((50.0, 50.0), (50.0, 700.0), (50.0, 450.0));
    click(&mut app, PointerButton::Secondary, on_row);
    assert!(entries(&log).is_empty(), "the row is behind it");
    click(&mut app, PointerButton::Secondary, on_sheet);
    assert!(entries(&log).is_empty(), "and so is the page around it");
    click(&mut app, PointerButton::Secondary, on_inside);
    assert_eq!(entries(&log), ["inside secondary"]);

    log.borrow_mut().clear();
    app.update(|| modal.set(false));
    click(&mut app, PointerButton::Secondary, on_row);
    assert_eq!(entries(&log), ["row secondary"], "no longer modal");
    press(&mut app, PointerButton::Secondary, on_row);
    app.update(|| modal.set(true));
    release(&mut app, PointerButton::Secondary, on_row);
    assert_eq!(
        entries(&log).len(),
        1,
        "a modal that came while it was held"
    );
}

/// Two screens of 400 by 800 dp, the first covered by the second, whose own box passes input
/// through while the first signal is true. The second signal hides the first screen from
/// accessibility services, as a stack of screens does with a covered one.
fn stacked_screens() -> (App, Log, Signal<bool>, Signal<bool>) {
    let made = slot::<(Signal<bool>, Signal<bool>)>();
    let out = Rc::clone(&made);
    let (app, log) = window(move |cx, log| {
        let (through, hidden) = (signal(false), signal(false));
        out.set(Some((through, hidden)));
        let below = boxed(cx, (0.0, 0.0, 400.0, 800.0));
        answer(cx, below, "below", log);
        cx.bind_semantics(below, move || Semantics {
            hidden: hidden.get(),
            ..Semantics::default()
        });
        let above = boxed(cx, (0.0, 0.0, 400.0, 800.0));
        cx.bind_pass_through(above, move || through.get());
        vec![below, above]
    });
    let (through, hidden) = take(&made);
    (app, log, through, hidden)
}

#[test]
fn a_covered_screen_takes_no_secondary_click() {
    let (mut app, log, through, hidden) = stacked_screens();
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "the screen above is hit");
    app.update(|| {
        through.set(true);
        hidden.set(true);
    });
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "nor when it is hit but hidden");
}

#[test]
fn a_secondary_click_goes_through_a_passing_element() {
    let (mut app, log, through, _) = stacked_screens();
    app.update(|| through.set(true));
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["below secondary"]);
}

#[test]
fn a_cancel_ends_a_secondary_press() {
    let (mut app, log) = target();
    let of_pointer = PointerEvent::touch(PointerPhase::Cancel, 0, 150.0, 125.0, 0);
    for cancel in [
        PointerEvent::cancel(0),
        of_pointer,
        of_pointer.with_button(PointerButton::Secondary),
    ] {
        press(&mut app, PointerButton::Secondary, MIDDLE);
        app.pointer(cancel);
        release(&mut app, PointerButton::Secondary, MIDDLE);
        assert!(entries(&log).is_empty(), "{cancel:?}");
    }
    let another = PointerEvent {
        id: 1,
        ..of_pointer
    };
    press(&mut app, PointerButton::Secondary, MIDDLE);
    app.pointer(another);
    app.pointer(up(1, 150.0, 125.0).with_button(PointerButton::Secondary));
    assert!(entries(&log).is_empty(), "another pointer's events");
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["a secondary"], "leave the press alone");
}

#[test]
fn a_secondary_click_at_no_number_runs_nothing() {
    let (mut app, log) = target();
    press(&mut app, PointerButton::Secondary, (f32::NAN, 125.0));
    release(&mut app, PointerButton::Secondary, MIDDLE);
    press(&mut app, PointerButton::Secondary, MIDDLE);
    release(&mut app, PointerButton::Secondary, (150.0, f32::INFINITY));
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert!(entries(&log).is_empty(), "the press ends all the same");
}

#[test]
fn a_panicking_secondary_click_is_kept() {
    let made = slot::<Signal<u32>>();
    let out = Rc::clone(&made);
    let (mut app, log) = window(move |cx, log| {
        let clicks = signal(0_u32);
        out.set(Some(clicks));
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        let l = Rc::clone(log);
        crate::effect(move || note(&l, &format!("saw {}", clicks.get())));
        cx.on_secondary_click_at(a, move |_, _| {
            clicks.update(|n| *n += 1);
            assert!(clicks.get_untracked() > 1, "the first click panics");
        });
        vec![a]
    });
    press(&mut app, PointerButton::Secondary, MIDDLE);
    let ran = catch_unwind(AssertUnwindSafe(|| {
        release(&mut app, PointerButton::Secondary, MIDDLE)
    }));
    assert!(ran.is_err(), "its panic goes on");
    assert_eq!(entries(&log), ["saw 0", "saw 1"], "after the effects ran");
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log).last().map(String::as_str), Some("saw 2"));
}

// ---- two buttons at once -------------------------------------------------------------------

#[test]
fn a_second_button_leaves_a_tap_alone() {
    let (mut app, log) = target();
    for second in [
        PointerButton::Secondary,
        PointerButton::Middle,
        PointerButton::Back,
    ] {
        press(&mut app, PointerButton::Primary, MIDDLE);
        press(&mut app, second, MIDDLE);
        release(&mut app, second, MIDDLE);
        assert_eq!(entries(&log), ["a press true"], "{second:?}");
        release(&mut app, PointerButton::Primary, MIDDLE);
        let tapped = ["a press true", "a press false", "a tap"];
        assert_eq!(entries(&log), tapped, "{second:?}");
        log.borrow_mut().clear();

        press(&mut app, PointerButton::Primary, MIDDLE);
        press(&mut app, second, MIDDLE);
        release(&mut app, PointerButton::Primary, MIDDLE);
        release(&mut app, second, MIDDLE);
        assert_eq!(entries(&log), tapped, "{second:?} lifted last");
        log.borrow_mut().clear();
    }
}

#[test]
fn a_second_button_leaves_a_pan_alone() {
    let (mut app, log) = window(|cx, log| {
        let a = boxed(cx, (0.0, 0.0, 400.0, 400.0));
        let l = Rc::clone(log);
        cx.on_pan(a, Axis::Vertical, move |p: PanEvent| {
            note(&l, &format!("{:?} {}", p.phase, p.dy));
        });
        answer(cx, a, "a", log);
        vec![a]
    });
    press(&mut app, PointerButton::Primary, (50.0, 50.0));
    app.pointer(mv(0, 50.0, 80.0));
    press(&mut app, PointerButton::Secondary, (50.0, 80.0));
    // A move is the primary button's, whatever button the host names on it.
    app.pointer(mv(0, 50.0, 90.0).with_button(PointerButton::Secondary));
    release(&mut app, PointerButton::Secondary, (50.0, 90.0));
    app.pointer(mv(0, 50.0, 100.0));
    release(&mut app, PointerButton::Primary, (50.0, 100.0));
    assert_eq!(
        entries(&log),
        ["Start 30", "Update 40", "Update 50", "End 50"]
    );
}

#[test]
fn a_primary_press_calls_off_a_secondary_one() {
    let (mut app, log) = target();
    let tapped = ["a press true", "a press false", "a tap"];
    press(&mut app, PointerButton::Secondary, MIDDLE);
    press(&mut app, PointerButton::Primary, MIDDLE);
    release(&mut app, PointerButton::Secondary, MIDDLE);
    release(&mut app, PointerButton::Primary, MIDDLE);
    assert_eq!(entries(&log), tapped, "the secondary lifted first");
    log.borrow_mut().clear();

    press(&mut app, PointerButton::Secondary, MIDDLE);
    press(&mut app, PointerButton::Primary, MIDDLE);
    release(&mut app, PointerButton::Primary, MIDDLE);
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), tapped, "the secondary lifted last");
}

#[test]
fn a_lost_release_never_blocks_a_button() {
    let (mut app, log) = target();
    press(&mut app, PointerButton::Secondary, (50.0, 700.0));
    press(&mut app, PointerButton::Secondary, MIDDLE);
    release(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["a secondary"], "the later press counts");
    log.borrow_mut().clear();

    press(&mut app, PointerButton::Secondary, MIDDLE);
    press(&mut app, PointerButton::Middle, MIDDLE);
    release(&mut app, PointerButton::Secondary, MIDDLE);
    release(&mut app, PointerButton::Middle, MIDDLE);
    assert!(entries(&log).is_empty(), "a middle press took its place");
}

#[test]
fn another_button_between_taps_is_no_double_tap() {
    let (mut app, log) = window(|cx, log| {
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        let l = Rc::clone(log);
        cx.on_tap(a, move || note(&l, "tap"));
        let l = Rc::clone(log);
        cx.on_double_tap_at(a, move |_, _| note(&l, "double tap"));
        vec![a]
    });
    for between in [
        PointerButton::Secondary,
        PointerButton::Middle,
        PointerButton::Back,
    ] {
        click(&mut app, PointerButton::Primary, MIDDLE);
        click(&mut app, between, MIDDLE);
        click(&mut app, PointerButton::Primary, MIDDLE);
        assert_eq!(entries(&log), ["tap", "tap"], "{between:?}");
        click(&mut app, PointerButton::Primary, MIDDLE);
        assert_eq!(entries(&log), ["tap", "tap", "double tap"]);
        log.borrow_mut().clear();
    }
}

#[test]
fn a_finger_counts_as_the_primary_button() {
    let (mut app, log) = target();
    let tapped = ["a press true", "a press false", "a tap"];
    let finger = 1;
    app.pointer(down(finger, 150.0, 125.0));
    click(&mut app, PointerButton::Secondary, MIDDLE);
    app.pointer(up(finger, 150.0, 125.0));
    assert_eq!(entries(&log), tapped, "it is down, so the mouse waits");
    log.borrow_mut().clear();

    press(&mut app, PointerButton::Secondary, MIDDLE);
    app.pointer(down(finger, 150.0, 125.0));
    release(&mut app, PointerButton::Secondary, MIDDLE);
    app.pointer(up(finger, 150.0, 125.0));
    assert_eq!(entries(&log), tapped, "it calls off the mouse's press");
}

#[test]
fn a_long_press_fires_beside_a_second_button() {
    let (mut app, log) = window(|cx, log| {
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        logging(cx, a, "a", log);
        let l = Rc::clone(log);
        cx.on_long_press(a, move || note(&l, "a long"));
        answer(cx, a, "a", log);
        vec![a]
    });
    press(&mut app, PointerButton::Primary, MIDDLE);
    press(&mut app, PointerButton::Secondary, MIDDLE);
    for frame in 1..60 {
        app.frame(frame * FRAME_NS);
    }
    let held = ["a press true", "a press false", "a long"];
    assert_eq!(entries(&log), held, "once");
    release(&mut app, PointerButton::Secondary, MIDDLE);
    release(&mut app, PointerButton::Primary, MIDDLE);
    assert_eq!(entries(&log), held, "and the releases run nothing");
}

#[test]
fn three_buttons_at_once_do_one_thing() {
    use PointerButton::{Back, Middle, Primary, Secondary};
    let (mut app, log, backs, _) = back_window();
    let tapped = ["a press true", "a press false", "a tap"];
    for (down, up) in [
        ([Primary, Secondary, Back], [Secondary, Back, Primary]),
        ([Secondary, Primary, Back], [Primary, Back, Secondary]),
        ([Back, Secondary, Primary], [Back, Primary, Secondary]),
    ] {
        for button in down {
            press(&mut app, button, MIDDLE);
        }
        for button in up {
            release(&mut app, button, MIDDLE);
        }
        assert_eq!(entries(&log), tapped, "{down:?}");
        assert!(backs.borrow().is_empty(), "{down:?}");
        log.borrow_mut().clear();
    }
    for button in [Secondary, Middle, Back] {
        press(&mut app, button, MIDDLE);
    }
    for button in [Secondary, Middle, Back] {
        release(&mut app, button, MIDDLE);
    }
    assert!(entries(&log).is_empty(), "the last one pressed counts");
    assert_eq!(backs.borrow().len(), 1);
}

#[test]
fn a_cancel_ends_a_lost_primary_press() {
    let (mut app, log) = target();
    press(&mut app, PointerButton::Primary, MIDDLE);
    // Its release is lost: the app still follows the gesture.
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(entries(&log), ["a press true"]);
    app.pointer(PointerEvent::cancel(0));
    click(&mut app, PointerButton::Secondary, MIDDLE);
    assert_eq!(
        entries(&log),
        ["a press true", "a press false", "a secondary"]
    );
}

#[test]
fn another_button_leaves_hover_as_it_is() {
    let made = slot::<Signal<f32>>();
    let out = Rc::clone(&made);
    let (mut app, log) = window(move |cx, log| {
        let shift = signal(0.0_f32);
        out.set(Some(shift));
        let a = boxed(cx, (0.0, 0.0, 400.0, 100.0));
        cx.bind_layout(a, move || placed(0.0, shift.get(), 400.0, 100.0));
        let l = Rc::clone(log);
        cx.on_hover_change(a, move |inside| note(&l, &format!("a {inside}")));
        vec![a]
    });
    let shift = take(&made);
    let at = (50.0, 50.0);
    app.hover(at.0, at.1, 0);
    press(&mut app, PointerButton::Primary, at);
    click(&mut app, PointerButton::Secondary, at);
    app.update(|| shift.set(200.0));
    app.frame(FRAME_NS).expect("it moved");
    assert_eq!(entries(&log), ["a true"], "the primary button still holds");

    release(&mut app, PointerButton::Primary, at);
    press(&mut app, PointerButton::Secondary, at);
    app.repaint_all();
    app.frame(2 * FRAME_NS).expect("repainted");
    assert_eq!(entries(&log), ["a true", "a false"], "a secondary does not");
}

// ---- the other buttons ---------------------------------------------------------------------

/// A window whose root goes back while the returned signal is true, over [`target`]'s element.
fn back_window() -> (App, Log, BackLog, Signal<bool>) {
    let made = slot::<Signal<bool>>();
    let out = Rc::clone(&made);
    let backs = BackLog::default();
    let given = Rc::clone(&backs);
    let (app, log) = window(move |cx, log| {
        let enabled = signal(true);
        out.set(Some(enabled));
        let stack = back_target(cx, "stack", enabled, true, &given);
        let a = boxed(cx, (100.0, 100.0, 100.0, 50.0));
        logging(cx, a, "a", log);
        answer(cx, a, "a", log);
        vec![stack, a]
    });
    (app, log, backs, take(&made))
}

#[test]
fn the_back_button_goes_back() {
    let (mut app, log, backs, _) = back_window();
    press(&mut app, PointerButton::Back, MIDDLE);
    assert!(backs.borrow().is_empty(), "nothing goes before the release");
    release(&mut app, PointerButton::Back, MIDDLE);
    assert_eq!(*backs.borrow(), [("stack", BackEvent::Invoked)]);
    release(&mut app, PointerButton::Back, MIDDLE);
    assert_eq!(backs.borrow().len(), 1, "a release with no press");
    assert!(entries(&log).is_empty(), "and the element hears nothing");
}

#[test]
fn the_back_button_at_the_root_does_nothing() {
    let (mut app, log, backs, enabled) = back_window();
    app.update(|| enabled.set(false));
    click(&mut app, PointerButton::Back, MIDDLE);
    assert!(backs.borrow().is_empty(), "the handler is not asked");
    assert!(entries(&log).is_empty());
    // The release decides, for a screen that went or came while the button was down.
    for (at_press, backs_run) in [(true, 0), (false, 1)] {
        app.update(|| enabled.set(at_press));
        press(&mut app, PointerButton::Back, MIDDLE);
        app.update(|| enabled.set(!at_press));
        release(&mut app, PointerButton::Back, MIDDLE);
        assert_eq!(backs.borrow().len(), backs_run, "enabled {at_press} first");
    }
}

#[test]
fn the_back_button_waits_for_no_touch() {
    let (mut app, log, backs, _) = back_window();
    let tapped = ["a press true", "a press false", "a tap"];
    press(&mut app, PointerButton::Primary, MIDDLE);
    click(&mut app, PointerButton::Back, MIDDLE);
    release(&mut app, PointerButton::Primary, MIDDLE);
    assert!(backs.borrow().is_empty(), "a press keeps its screen");
    assert_eq!(entries(&log), tapped);
    // A finger that goes down while the mouse's Back is held, on a screen with both.
    press(&mut app, PointerButton::Back, MIDDLE);
    app.pointer(down(1, 150.0, 125.0));
    release(&mut app, PointerButton::Back, MIDDLE);
    assert!(backs.borrow().is_empty(), "nor is it taken from a finger");
    press(&mut app, PointerButton::Back, MIDDLE);
    release(&mut app, PointerButton::Back, MIDDLE);
    assert!(backs.borrow().is_empty(), "whatever pointer holds it");
    app.pointer(up(1, 150.0, 125.0));
    click(&mut app, PointerButton::Back, MIDDLE);
    assert_eq!(backs.borrow().len(), 1);
}

#[test]
fn a_middle_press_does_nothing_by_default() {
    let (mut app, log, backs, _) = back_window();
    for button in [PointerButton::Middle, PointerButton::Forward] {
        assert!(!press(&mut app, button, MIDDLE), "{button:?}");
        assert!(!release(&mut app, button, MIDDLE), "{button:?}");
        assert!(entries(&log).is_empty(), "{button:?}");
        assert!(backs.borrow().is_empty(), "{button:?}");
        assert!(app.frame(FRAME_NS).is_none(), "{button:?}");
    }
}

#[test]
fn a_primary_press_is_a_touch_as_before() {
    assert_eq!(down(0, 1.0, 2.0).button, PointerButton::Primary);
    assert_eq!(PointerEvent::cancel(0).button, PointerButton::Primary);
    assert_eq!(PointerButton::default(), PointerButton::Primary);
    let (mut app, log) = target();
    click(&mut app, PointerButton::Primary, MIDDLE);
    let named = entries(&log);
    log.borrow_mut().clear();
    app.pointer(down(0, 150.0, 125.0));
    app.pointer(up(0, 150.0, 125.0));
    assert_eq!(entries(&log), named, "as an event that names no button");
    assert_eq!(named, ["a press true", "a press false", "a tap"]);
}
