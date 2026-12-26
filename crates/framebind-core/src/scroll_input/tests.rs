//! Scroll input through `App`: routing to the view under the pointer, the axis choice, scroll
//! chaining, the element a trackpad scroll holds, refused input, and what scroll input leaves
//! alone (taps, the focus mode, frames at rest).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{AxisScroll, ScrollInput, ScrollInputPhase};
use crate::test_support::{NO_KEYS, painter, placed};
use crate::testing::{self, AppCounts};
use crate::{
    App, Axis, BuildCx, ElementId, Key, KeyEvent, PointerEvent, PointerPhase, Rgba, Visual,
};

const SCALE: f32 = 2.0;
const FRAME_NS: i64 = 16_000_000;
const RING: Rgba = Rgba(250, 10, 250, 255);

/// What the handlers of one test were called with, by name.
type Log = Rc<RefCell<Vec<(&'static str, AxisScroll)>>>;

/// Makes a box of `frame` (x, y, w, h in dp) with a scroll handler named `name`
/// along `axis` that logs what it gets and answers `takes`.
fn scroller(
    cx: &mut BuildCx,
    frame: (f32, f32, f32, f32),
    axis: Axis,
    name: &'static str,
    log: &Log,
    takes: &Rc<Cell<bool>>,
) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(frame.0, frame.1, frame.2, frame.3));
    let (log, takes) = (Rc::clone(log), Rc::clone(takes));
    cx.on_scroll_input(e, axis, move |s| {
        log.borrow_mut().push((name, s));
        takes.get()
    });
    e
}

/// An app of 400 x 800 dp at 2 px per dp, drawn once, whose root holds what `build` returns.
fn app_of(build: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> App {
    app_at(SCALE, build)
}

/// [`app_of`] with a viewport of 400 x 800 dp at `scale` px per dp.
fn app_at(scale: f32, build: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let children = build(cx);
            cx.set_children(root, &children);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(0).expect("the first frame");
    app
}

fn log_of(log: &Log) -> Vec<(&'static str, AxisScroll)> {
    log.borrow().clone()
}

fn yes() -> Rc<Cell<bool>> {
    Rc::new(Cell::new(true))
}

/// A scroll input at (`x`, `y`) dp, moving by (`dx`, `dy`) dp, in px.
fn input(x: f32, y: f32, dx: f32, dy: f32, phase: ScrollInputPhase) -> ScrollInput {
    ScrollInput::new(
        x * SCALE,
        y * SCALE,
        dx * SCALE,
        dy * SCALE,
        FRAME_NS,
        phase,
    )
}

fn step(x: f32, y: f32, dx: f32, dy: f32) -> ScrollInput {
    input(x, y, dx, dy, ScrollInputPhase::Step)
}

/// A boxes-in-a-box app: an outer box (0, 0, 200, 200) with an inner box (0, 0, 100, 100).
fn nested(outer: Axis, inner: Axis, takes: (bool, bool)) -> (App, Log) {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let app = app_of(move |cx| {
        let outer_takes = Rc::new(Cell::new(takes.0));
        let inner_takes = Rc::new(Cell::new(takes.1));
        let o = scroller(
            cx,
            (0.0, 0.0, 200.0, 200.0),
            outer,
            "outer",
            &l,
            &outer_takes,
        );
        let i = scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            inner,
            "inner",
            &l,
            &inner_takes,
        );
        cx.set_children(o, &[i]);
        vec![o]
    });
    (app, log)
}

#[test]
fn scroll_input_reaches_the_view_under_it() {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let mut app = app_of(move |cx| {
        let left = scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "left",
            &l,
            &yes(),
        );
        let right = scroller(
            cx,
            (100.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "right",
            &l,
            &yes(),
        );
        // Both sit in a view that would take the input too, if it got it first.
        let both = scroller(
            cx,
            (0.0, 0.0, 200.0, 100.0),
            Axis::Vertical,
            "both",
            &l,
            &yes(),
        );
        cx.set_children(both, &[left, right]);
        vec![both]
    });
    app.scroll_input(step(150.0, 50.0, 0.0, 30.0));
    assert_eq!(
        log_of(&log),
        [("right", AxisScroll::Step { delta_dp: 30.0 })],
        "only the right one, in dp"
    );
    // Nothing is under this point.
    log.borrow_mut().clear();
    app.scroll_input(step(300.0, 300.0, 0.0, 30.0));
    assert!(log_of(&log).is_empty());
}

#[test]
fn deltas_and_velocities_arrive_in_dp() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, true));
    let began = input(50.0, 50.0, 0.0, 0.0, ScrollInputPhase::Begin);
    app.scroll_input(began);
    let update = input(50.0, 50.0, 0.0, 12.5, ScrollInputPhase::Update);
    app.scroll_input(update);
    let end = ScrollInputPhase::End {
        velocity: [10.0, 3_000.0],
    };
    app.scroll_input(input(50.0, 50.0, 0.0, 0.0, end));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Begin { delta_dp: 0.0 }),
            ("inner", AxisScroll::Update { delta_dp: 12.5 }),
            (
                "inner",
                AxisScroll::End {
                    velocity_dp: 1_500.0
                }
            ),
        ],
        "the vertical velocity of 3,000 px/s is 1,500 dp/s"
    );
}

#[test]
fn the_larger_axis_picks_the_handler() {
    let (mut app, log) = nested(Axis::Horizontal, Axis::Vertical, (true, true));
    app.scroll_input(step(50.0, 50.0, 2.0, 10.0));
    assert_eq!(
        log_of(&log),
        [("inner", AxisScroll::Step { delta_dp: 10.0 })]
    );
    log.borrow_mut().clear();
    app.scroll_input(step(50.0, 50.0, 10.0, 2.0));
    assert_eq!(
        log_of(&log),
        [("outer", AxisScroll::Step { delta_dp: 10.0 })],
        "the outer horizontal handler, with its own axis's delta"
    );
}

#[test]
fn a_both_axis_handler_gets_the_larger_delta() {
    let (mut app, log) = nested(Axis::Both, Axis::Both, (true, true));
    app.scroll_input(step(50.0, 50.0, 2.0, 10.0));
    app.scroll_input(step(50.0, 50.0, -10.0, 2.0));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Step { delta_dp: 10.0 }),
            ("inner", AxisScroll::Step { delta_dp: -10.0 }),
        ]
    );
}

#[test]
fn an_edge_passes_scroll_outwards() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, false));
    app.scroll_input(step(50.0, 50.0, 0.0, 20.0));
    let same = AxisScroll::Step { delta_dp: 20.0 };
    assert_eq!(log_of(&log), [("inner", same), ("outer", same)]);
}

#[test]
fn a_trackpad_scroll_keeps_its_target() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, true));
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    // The pointer moved over the outer box only.
    app.scroll_input(input(150.0, 150.0, 0.0, 8.0, ScrollInputPhase::Update));
    let end = ScrollInputPhase::End {
        velocity: [0.0, 400.0],
    };
    app.scroll_input(input(150.0, 150.0, 0.0, 0.0, end));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Begin { delta_dp: 1.0 }),
            ("inner", AxisScroll::Update { delta_dp: 8.0 }),
            ("inner", AxisScroll::End { velocity_dp: 200.0 }),
        ]
    );
    // After the end, an update goes nowhere, and the next begin routes afresh.
    log.borrow_mut().clear();
    app.scroll_input(input(150.0, 150.0, 0.0, 8.0, ScrollInputPhase::Update));
    assert!(log_of(&log).is_empty(), "nothing is held after the end");
    app.scroll_input(input(150.0, 150.0, 0.0, 1.0, ScrollInputPhase::Begin));
    assert_eq!(
        log_of(&log),
        [("outer", AxisScroll::Begin { delta_dp: 1.0 })]
    );
}

#[test]
fn a_begin_nothing_takes_holds_nothing() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (false, false));
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 0.0, 8.0, ScrollInputPhase::Update));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Begin { delta_dp: 1.0 }),
            ("outer", AxisScroll::Begin { delta_dp: 1.0 }),
            ("outer", AxisScroll::Begin { delta_dp: 0.0 }),
            ("inner", AxisScroll::Begin { delta_dp: 0.0 }),
        ],
        "every handler is asked twice at most, and the update has no holder"
    );
}

#[test]
fn a_new_begin_releases_the_held_scroll() {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let mut app = app_of(move |cx| {
        vec![scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "view",
            &l,
            &yes(),
        )]
    });
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 0.0, 5.0, ScrollInputPhase::Update));
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    assert_eq!(
        log_of(&log),
        [
            ("view", AxisScroll::Begin { delta_dp: 1.0 }),
            ("view", AxisScroll::Update { delta_dp: 5.0 }),
            ("view", AxisScroll::End { velocity_dp: 0.0 }),
            ("view", AxisScroll::Begin { delta_dp: 1.0 }),
        ]
    );
}

#[test]
fn a_step_leaves_a_held_scroll_alone() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, true));
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    app.scroll_input(step(150.0, 150.0, 0.0, 6.0));
    app.scroll_input(input(150.0, 150.0, 0.0, 8.0, ScrollInputPhase::Update));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Begin { delta_dp: 1.0 }),
            ("outer", AxisScroll::Step { delta_dp: 6.0 }),
            ("inner", AxisScroll::Update { delta_dp: 8.0 }),
        ]
    );
}

#[test]
fn a_removed_holder_gets_no_more_calls() {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let shown = Rc::new(Cell::new(None::<crate::Signal<bool>>));
    let sh = Rc::clone(&shown);
    let mut app = App::new(painter(), move || {
        let present = crate::signal(true);
        sh.set(Some(present));
        let l = Rc::clone(&l);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let l = Rc::clone(&l);
            cx.bind_children(root, move |cx| {
                if !present.get() {
                    return Vec::new();
                }
                vec![scroller(
                    cx,
                    (0.0, 0.0, 100.0, 100.0),
                    Axis::Vertical,
                    "view",
                    &l,
                    &yes(),
                )]
            });
            root
        }
    });
    app.set_viewport(800, 1_600, SCALE);
    app.frame(0).expect("the first frame");
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    let present = shown.get().expect("made at the build");
    app.update(|| present.set(false));
    app.frame(FRAME_NS).expect("repaint without it");
    log.borrow_mut().clear();
    app.scroll_input(input(50.0, 50.0, 0.0, 5.0, ScrollInputPhase::Update));
    let end = ScrollInputPhase::End {
        velocity: [0.0, 100.0],
    };
    app.scroll_input(input(50.0, 50.0, 0.0, 0.0, end));
    assert!(log_of(&log).is_empty(), "the element is gone");
}

#[test]
fn non_finite_scroll_input_is_refused() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, true));
    let finite = input(50.0, 50.0, 0.0, 5.0, ScrollInputPhase::Step);
    app.scroll_input(finite);
    assert!(!log_of(&log).is_empty(), "a good one runs");
    log.borrow_mut().clear();
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for v in bad {
        let e = |x, y, dx, dy, phase| ScrollInput::new(x, y, dx, dy, FRAME_NS, phase);
        let end = |velocity| ScrollInputPhase::End { velocity };
        let refused = [
            e(v, 100.0, 0.0, 5.0, ScrollInputPhase::Step),
            e(100.0, v, 0.0, 5.0, ScrollInputPhase::Step),
            e(100.0, 100.0, v, 5.0, ScrollInputPhase::Step),
            e(100.0, 100.0, 0.0, v, ScrollInputPhase::Step),
            e(100.0, 100.0, 0.0, v, ScrollInputPhase::Begin),
            e(100.0, 100.0, 0.0, v, ScrollInputPhase::Update),
            e(100.0, 100.0, 0.0, 0.0, end([v, 0.0])),
            e(100.0, 100.0, 0.0, 0.0, end([0.0, v])),
        ];
        for r in refused {
            assert!(!app.scroll_input(r), "{r:?} is refused");
        }
    }
    assert!(log_of(&log).is_empty(), "no handler ran");
}

/// A button 100 x 100 dp with a tap, a press and a focus ring, and the calls it got.
fn button_app() -> (App, Rc<Cell<u32>>) {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let app = app_of(move |cx| {
        let b = cx.element();
        cx.bind_layout(b, || placed(0.0, 0.0, 100.0, 100.0));
        cx.bind_visual(b, || {
            Visual::default()
                .background(Rgba(200, 200, 200, 255))
                .focus_ring(RING)
        });
        let (t1, t2) = (Rc::clone(&t), Rc::clone(&t));
        cx.on_tap(b, move || t1.set(t1.get() + 1));
        cx.on_press_change(b, move |down| t2.set(t2.get() + 100 * u32::from(down)));
        vec![b]
    });
    (app, taps)
}

/// The focus rings in the next frame, `None` when no frame is wanted: nothing changed.
fn rings(app: &mut App, now_ns: i64) -> Option<usize> {
    let scene = app.frame(now_ns)?.scene;
    let drawn = testing::instances(&scene);
    Some(drawn.quads.iter().filter(|q| q.border[3] > 0.0).count())
}

#[test]
fn scroll_input_never_taps_or_focuses() {
    let (mut app, taps) = button_app();
    app.scroll_input(step(50.0, 50.0, 0.0, 20.0));
    assert_eq!(taps.get(), 0, "no press and no tap");
    assert_eq!(rings(&mut app, FRAME_NS), None, "touch mode: no change");
    // A key puts the app in key mode; scrolling leaves it there.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NO_KEYS)));
    assert_eq!(rings(&mut app, 2 * FRAME_NS), Some(1), "a ring");
    app.scroll_input(step(50.0, 50.0, 0.0, 20.0));
    assert_eq!(rings(&mut app, 3 * FRAME_NS), None, "the ring stays");
    assert_eq!(taps.get(), 0);
    // A pointer event does end key mode, so the check can fail.
    let down = PointerEvent::touch(PointerPhase::Down, 0, 100.0, 100.0, 4 * FRAME_NS);
    app.pointer(down);
    assert_eq!(rings(&mut app, 4 * FRAME_NS), Some(0), "the ring is gone");
}

#[test]
fn scroll_input_wants_no_frame_at_rest() {
    let moves = Rc::new(Cell::new(false));
    let log: Log = Rc::default();
    let (l, m) = (Rc::clone(&log), Rc::clone(&moves));
    let mut app = app_of(move |cx| {
        vec![scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "view",
            &l,
            &m,
        )]
    });
    assert!(
        !app.scroll_input(step(50.0, 50.0, 0.0, 5.0)),
        "no one takes it"
    );
    assert!(
        !app.scroll_input(step(300.0, 300.0, 0.0, 5.0)),
        "nothing there"
    );
    // A taken scroll that changes nothing on screen wants none either.
    moves.set(true);
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    let end = ScrollInputPhase::End {
        velocity: [0.0, 0.0],
    };
    moves.set(false);
    assert!(!app.scroll_input(input(50.0, 50.0, 0.0, 0.0, end)));
    assert!(!app.scroll_input(input(50.0, 50.0, 0.0, 5.0, ScrollInputPhase::Update)));
}

#[test]
fn a_handler_that_draws_wants_a_frame() {
    let offset = Rc::new(Cell::new(0.0_f32));
    let o = Rc::clone(&offset);
    let mut app = app_of(move |cx| {
        let e = cx.element();
        cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
        let shown = crate::signal(0.0_f32);
        cx.bind_visual(e, move || {
            Visual::default().background(Rgba(shown.get() as u8, 0, 0, 255))
        });
        let o = Rc::clone(&o);
        cx.on_scroll_input(e, Axis::Vertical, move |s| {
            if let AxisScroll::Step { delta_dp } = s {
                o.set(o.get() + delta_dp);
                shown.set(o.get());
            }
            true
        });
        vec![e]
    });
    assert!(app.scroll_input(step(50.0, 50.0, 0.0, 10.0)));
    assert_eq!(offset.get(), 10.0);
}

#[test]
fn a_steady_update_makes_nothing_new() {
    let seen = Rc::new(Cell::new(0.0_f32));
    let s = Rc::clone(&seen);
    let mut app = app_of(move |cx| {
        let e = cx.element();
        cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
        let s = Rc::clone(&s);
        cx.on_scroll_input(e, Axis::Vertical, move |a| {
            if let AxisScroll::Update { delta_dp } = a {
                s.set(s.get() + delta_dp);
            }
            true
        });
        vec![e]
    });
    app.scroll_input(input(50.0, 50.0, 0.0, 1.0, ScrollInputPhase::Begin));
    let update = input(50.0, 50.0, 0.0, 2.0, ScrollInputPhase::Update);
    // Two warm-up updates give the kept lists their room.
    app.scroll_input(update);
    app.scroll_input(update);
    let counts = AppCounts::of(&app);
    for _ in 0..10 {
        assert!(
            !app.scroll_input(update),
            "the handler changes nothing drawn"
        );
    }
    assert_eq!(AppCounts::of(&app), counts, "no node, layout or measure");
    assert_eq!(seen.get(), 24.0, "every update arrived");
}

#[test]
fn a_begin_delta_picks_the_axis_and_the_handler() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Horizontal, (true, true));
    // A horizontal first move reaches the horizontal view inside the vertical one.
    app.scroll_input(input(50.0, 50.0, 6.0, 0.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 6.0, 1.0, ScrollInputPhase::Update));
    assert_eq!(
        log_of(&log),
        [
            ("inner", AxisScroll::Begin { delta_dp: 6.0 }),
            ("inner", AxisScroll::Update { delta_dp: 6.0 }),
        ]
    );
    // A delta of (0, 0) picks the vertical axis: the vertical view around it.
    let end = ScrollInputPhase::End { velocity: [0.0; 2] };
    app.scroll_input(input(50.0, 50.0, 0.0, 0.0, end));
    log.borrow_mut().clear();
    app.scroll_input(input(50.0, 50.0, 0.0, 0.0, ScrollInputPhase::Begin));
    assert_eq!(
        log_of(&log),
        [("outer", AxisScroll::Begin { delta_dp: 0.0 })]
    );
}

#[test]
fn an_end_with_no_begin_does_nothing() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, true));
    let end = ScrollInputPhase::End {
        velocity: [0.0, 900.0],
    };
    assert!(!app.scroll_input(input(50.0, 50.0, 0.0, 0.0, end)));
    assert!(log_of(&log).is_empty(), "nothing was held to end");
}

#[test]
fn a_value_that_overflows_in_dp_is_refused() {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let mut app = app_at(0.5, move |cx| {
        vec![scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "view",
            &l,
            &yes(),
        )]
    });
    let at = |dy, phase| ScrollInput::new(10.0, 10.0, 0.0, dy, FRAME_NS, phase);
    // The values are finite in px; at 0.5 px per dp they are 2 x f32::MAX in dp.
    assert!(!app.scroll_input(at(f32::MAX, ScrollInputPhase::Step)));
    assert!(!app.scroll_input(at(f32::MAX, ScrollInputPhase::Update)));
    let end = ScrollInputPhase::End {
        velocity: [0.0, f32::MAX],
    };
    assert!(!app.scroll_input(at(0.0, end)));
    let far = ScrollInput::new(f32::MAX, 10.0, 0.0, 4.0, FRAME_NS, ScrollInputPhase::Step);
    assert!(!app.scroll_input(far));
    assert!(log_of(&log).is_empty(), "no handler ran");
    // A large value that stays finite in dp goes through.
    app.scroll_input(at(1.0e30, ScrollInputPhase::Step));
    assert_eq!(
        log_of(&log),
        [("view", AxisScroll::Step { delta_dp: 2.0e30 })]
    );
}

#[test]
fn steps_keep_the_hit_path_list() {
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (false, false));
    // Warm-up: the kept list gets its room.
    app.scroll_input(step(50.0, 50.0, 0.0, 4.0));
    app.scroll_input(step(50.0, 50.0, 0.0, 4.0));
    let before = app.kept_path_growths();
    for _ in 0..10 {
        assert!(!app.scroll_input(step(50.0, 50.0, 0.0, 4.0)));
    }
    assert_eq!(app.kept_path_growths(), before, "no list grown per event");
    assert_eq!(log_of(&log).len(), 24, "each step reached both handlers");
}

#[test]
fn a_begin_at_an_edge_passes_outwards() {
    // The inner view refuses the move (it is at its edge); the outer one takes the begin with
    // the same delta and holds the scroll.
    let (mut app, log) = nested(Axis::Vertical, Axis::Vertical, (true, false));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Update));
    let same = AxisScroll::Begin { delta_dp: 20.0 };
    assert_eq!(
        log_of(&log),
        [
            ("inner", same),
            ("outer", same),
            ("outer", AxisScroll::Update { delta_dp: 20.0 }),
        ]
    );
}

/// An outer box (0, 0, 200, 200) holding an inner one (0, 0, 100, 100), both vertical. Each takes
/// a begin only when it has no direction (a delta of 0, as a view does at its edge) and `takes`
/// says it does: (outer, inner).
fn nested_pickers(takes: (bool, bool)) -> (App, Log) {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let app = app_of(move |cx| {
        let picky = |cx: &mut BuildCx, frame, name: &'static str, takes: bool| {
            let e = cx.element();
            cx.bind_layout(e, move || placed(0.0, 0.0, frame, frame));
            let log = Rc::clone(&l);
            cx.on_scroll_input(e, Axis::Vertical, move |s| {
                log.borrow_mut().push((name, s));
                takes && matches!(s, AxisScroll::Begin { delta_dp } if delta_dp == 0.0)
            });
            e
        };
        let outer = picky(cx, 200.0, "outer", takes.0);
        let inner = picky(cx, 100.0, "inner", takes.1);
        cx.set_children(outer, &[inner]);
        vec![outer]
    });
    (app, log)
}

#[test]
fn an_unclaimed_begin_goes_to_the_outermost() {
    let (mut app, log) = nested_pickers((true, true));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Update));
    let moving = AxisScroll::Begin { delta_dp: 20.0 };
    assert_eq!(
        log_of(&log),
        [
            ("inner", moving),
            ("outer", moving),
            // The second pass: the outermost view, with no direction.
            ("outer", AxisScroll::Begin { delta_dp: 0.0 }),
            ("outer", AxisScroll::Update { delta_dp: 20.0 }),
        ],
        "the outermost view holds the scroll the others refused"
    );
}

#[test]
fn the_second_pass_walks_inwards() {
    // The outer view has nothing to scroll and refuses even a begin with no direction; the
    // inner one takes it.
    let (mut app, log) = nested_pickers((false, true));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Begin));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Update));
    let moving = AxisScroll::Begin { delta_dp: 20.0 };
    let none = AxisScroll::Begin { delta_dp: 0.0 };
    assert_eq!(
        log_of(&log),
        [
            ("inner", moving),
            ("outer", moving),
            ("outer", none),
            ("inner", none),
            ("inner", AxisScroll::Update { delta_dp: 20.0 }),
        ],
        "outermost first, inwards until one takes it, and it holds the scroll"
    );
}

#[test]
fn the_second_pass_is_for_a_begin_only() {
    let (mut app, log) = nested_pickers((true, true));
    app.scroll_input(step(50.0, 50.0, 0.0, 20.0));
    let moving = AxisScroll::Step { delta_dp: 20.0 };
    assert_eq!(log_of(&log), [("inner", moving), ("outer", moving)]);
}

#[test]
fn a_begin_with_no_direction_is_offered_once() {
    let (mut app, log) = nested_pickers((true, true));
    app.scroll_input(input(50.0, 50.0, 0.0, 0.0, ScrollInputPhase::Begin));
    let none = AxisScroll::Begin { delta_dp: 0.0 };
    assert_eq!(
        log_of(&log),
        [("inner", none)],
        "the innermost takes it, and a scroll of 0 is not offered twice"
    );
}

#[test]
fn the_second_pass_skips_views_of_another_axis() {
    // The outermost view is horizontal: the second pass goes to the outermost view along the
    // axis the begin picked, which is the vertical one inside it.
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let mut app = app_of(move |cx| {
        let make = |cx: &mut BuildCx, axis, frame, name: &'static str| {
            let e = cx.element();
            cx.bind_layout(e, move || placed(0.0, 0.0, frame, frame));
            let log = Rc::clone(&l);
            cx.on_scroll_input(e, axis, move |s| {
                log.borrow_mut().push((name, s));
                matches!(s, AxisScroll::Begin { delta_dp } if delta_dp == 0.0)
            });
            e
        };
        let page = make(cx, Axis::Horizontal, 200.0, "page");
        let list = make(cx, Axis::Vertical, 100.0, "list");
        cx.set_children(page, &[list]);
        vec![page]
    });
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Begin));
    let moving = AxisScroll::Begin { delta_dp: 20.0 };
    assert_eq!(
        log_of(&log),
        [
            ("list", moving),
            ("list", AxisScroll::Begin { delta_dp: 0.0 })
        ]
    );
}

#[test]
fn a_both_handler_gets_the_larger_begin_delta() {
    let (mut app, log) = nested(Axis::Both, Axis::Both, (true, true));
    app.scroll_input(input(50.0, 50.0, 3.0, -10.0, ScrollInputPhase::Begin));
    app.scroll_input(input(
        50.0,
        50.0,
        0.0,
        0.0,
        ScrollInputPhase::End { velocity: [0.0; 2] },
    ));
    app.scroll_input(input(50.0, 50.0, 12.0, 2.0, ScrollInputPhase::Begin));
    assert_eq!(
        log_of(&log)
            .into_iter()
            .filter(|(_, s)| matches!(s, AxisScroll::Begin { .. }))
            .collect::<Vec<_>>(),
        [
            ("inner", AxisScroll::Begin { delta_dp: -10.0 }),
            ("inner", AxisScroll::Begin { delta_dp: 12.0 }),
        ]
    );
}

// ---- `App::offer_scroll_begin`: the first pass only.

/// One vertical view (0, 0, 100, 100) that takes a begin with a direction when `with_move` is
/// set, a begin with no direction (a `delta_dp` of 0, the second pass's offer) when `with_none`
/// is set, and logs every event it gets.
fn one_view(with_move: bool, with_none: bool) -> (App, Log) {
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let app = app_of(move |cx| {
        let e = cx.element();
        cx.bind_layout(e, || placed(0.0, 0.0, 100.0, 100.0));
        let log = Rc::clone(&l);
        cx.on_scroll_input(e, Axis::Vertical, move |s| {
            log.borrow_mut().push(("view", s));
            match s {
                AxisScroll::Begin { delta_dp: 0.0 } => with_none,
                AxisScroll::Begin { .. } => with_move,
                _ => true,
            }
        });
        vec![e]
    });
    (app, log)
}

fn begin(dy: f32) -> ScrollInput {
    input(50.0, 50.0, 0.0, dy, ScrollInputPhase::Begin)
}

const MOVING: AxisScroll = AxisScroll::Begin { delta_dp: 20.0 };
const NO_DIRECTION: AxisScroll = AxisScroll::Begin { delta_dp: 0.0 };

#[test]
fn an_offered_begin_skips_the_second_pass() {
    // A view at its start refuses a begin with a direction and takes one with none.
    let (mut app, log) = one_view(false, true);
    assert!(!app.offer_scroll_begin(begin(20.0)), "nothing took it");
    assert_eq!(log_of(&log), [("view", MOVING)], "one begin, no offer of 0");
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Update));
    assert_eq!(log_of(&log).len(), 1, "and nothing is held");
}

#[test]
fn a_taken_offer_holds_the_scroll() {
    let (mut app, log) = one_view(true, false);
    assert!(app.offer_scroll_begin(begin(20.0)), "the view took it");
    let end = ScrollInputPhase::End {
        velocity: [0.0, 400.0],
    };
    app.scroll_input(input(300.0, 300.0, 0.0, 5.0, ScrollInputPhase::Update));
    app.scroll_input(input(300.0, 300.0, 0.0, 0.0, end));
    assert_eq!(
        log_of(&log),
        [
            ("view", MOVING),
            ("view", AxisScroll::Update { delta_dp: 5.0 }),
            ("view", AxisScroll::End { velocity_dp: 200.0 }),
        ],
        "one begin; the update and the end reach it wherever the pointer is"
    );
}

#[test]
fn scroll_input_still_offers_twice() {
    // The same view through `scroll_input`: refused with its direction, taken with none.
    let (mut app, log) = one_view(false, true);
    app.scroll_input(begin(20.0));
    app.scroll_input(input(50.0, 50.0, 0.0, 20.0, ScrollInputPhase::Update));
    assert_eq!(
        log_of(&log),
        [
            ("view", MOVING),
            ("view", NO_DIRECTION),
            ("view", AxisScroll::Update { delta_dp: 20.0 }),
        ],
        "the second pass holds the scroll for the view at its start"
    );
}

#[test]
fn offer_refuses_other_phases() {
    let (mut app, log) = one_view(true, true);
    let end = ScrollInputPhase::End { velocity: [0.0; 2] };
    for phase in [ScrollInputPhase::Step, ScrollInputPhase::Update, end] {
        assert!(!app.offer_scroll_begin(input(50.0, 50.0, 0.0, 20.0, phase)));
    }
    assert!(log_of(&log).is_empty(), "no handler ran");
}

#[test]
fn offer_refuses_a_non_finite_begin() {
    let (mut app, log) = one_view(true, true);
    assert!(!app.offer_scroll_begin(begin(f32::NAN)));
    let far = ScrollInput::new(
        f32::INFINITY,
        10.0,
        0.0,
        4.0,
        FRAME_NS,
        ScrollInputPhase::Begin,
    );
    assert!(!app.offer_scroll_begin(far));
    assert!(log_of(&log).is_empty(), "no handler ran");

    // Finite in px, not in dp at half a pixel per dp.
    let log: Log = Rc::default();
    let l = Rc::clone(&log);
    let mut app = app_at(0.5, move |cx| {
        vec![scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "view",
            &l,
            &yes(),
        )]
    });
    let huge = ScrollInput::new(10.0, 10.0, 0.0, f32::MAX, FRAME_NS, ScrollInputPhase::Begin);
    assert!(!app.offer_scroll_begin(huge));
    assert!(log_of(&log).is_empty(), "no handler ran");
}

#[test]
fn offer_ends_a_held_scroll_first() {
    let takes = yes();
    let log: Log = Rc::default();
    let (l, t) = (Rc::clone(&log), Rc::clone(&takes));
    let mut app = app_of(move |cx| {
        vec![scroller(
            cx,
            (0.0, 0.0, 100.0, 100.0),
            Axis::Vertical,
            "view",
            &l,
            &t,
        )]
    });
    assert!(app.offer_scroll_begin(begin(20.0)));
    takes.set(false);
    assert!(!app.offer_scroll_begin(begin(20.0)), "the view refuses now");
    app.scroll_input(input(50.0, 50.0, 0.0, 5.0, ScrollInputPhase::Update));
    assert_eq!(
        log_of(&log),
        [
            ("view", MOVING),
            ("view", AxisScroll::End { velocity_dp: 0.0 }),
            ("view", MOVING),
        ],
        "the held scroll ended with no velocity, and the refused begin holds nothing"
    );
}

/// What one taken begin leaves behind: the app's counts and the hit path's growths, before and
/// after it.
fn after_a_taken_begin(offer: bool) -> (AppCounts, AppCounts, usize, usize) {
    let (mut app, _log) = one_view(true, false);
    let take = |app: &mut App| {
        if offer {
            assert!(app.offer_scroll_begin(begin(20.0)));
        } else {
            app.scroll_input(begin(20.0));
        }
    };
    take(&mut app); // warm-up: the kept list gets its room
    let (before, growths) = (AppCounts::of(&app), app.kept_path_growths());
    take(&mut app);
    (
        before,
        AppCounts::of(&app),
        growths,
        app.kept_path_growths(),
    )
}

/// `framebind-core` forbids `unsafe`, so it cannot count heap operations; the heap count of the
/// offer is in `framebind-apple`'s `ffi/tests/swipe.rs`. Here the counts the app keeps stand in:
/// a taken begin makes no element, no node and no growth, offered or through `scroll_input`.
#[test]
fn offer_counts_like_scroll_input() {
    for offer in [true, false] {
        let (before, after, growths, grown) = after_a_taken_begin(offer);
        assert_eq!(before, after, "offer {offer}: nothing made");
        assert_eq!(growths, grown, "offer {offer}: no kept list grew");
    }
}
