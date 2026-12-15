//! The two-finger trackpad swipe, through `framebind_host_scroll` and
//! `framebind_host_trackpad_back`: when a horizontal scroll goes Back and when a scroll view
//! keeps it, on a root with a scroller model (`AppMode::SwipePages`) and on the gallery.

use super::back::{recorded, started_left};
use super::*;
use crate::codes::{BACK_PROGRESS, EDGE_NONE, SCROLL_CANCEL, SWIPE_BEGIN};

/// Over the scroller of `AppMode::SwipePages` (its top half), and below it, in px at `SCALE`.
const TOP: (f32, f32) = (390.0, 400.0);
const BOTTOM: (f32, f32) = (390.0, 1300.0);
/// The layer's width in the tests, in px.
const WIDTH_PX: f32 = 780.0;
const NOTHING: (f32, f32) = (0.0, 0.0);

/// The root of `AppMode::SwipePages` drawing into a fake backend at 780 by 1688 px, with its
/// scroller `offset_dp` from its start and `can_go_back` for its back handler. Trackpad Back is
/// switched on when `back_on`; a host never told is off. Nothing is recorded yet.
fn swipe_host(back_on: bool, offset_dp: f32, can_go_back: bool) -> (i64, Clock) {
    SWIPE_CAN_GO_BACK.set(can_go_back);
    SCROLLER_OFFSET.set(offset_dp);
    APP_MODE.set(AppMode::SwipePages);
    let (fake, _probe) = FakeBackend::new();
    let (host, clock) = gallery_host(780, 1688, fake);
    APP_MODE.set(AppMode::Declared);
    SWIPE_CAN_GO_BACK.set(true);
    if back_on {
        framebind_host_trackpad_back(host, true);
    }
    recorded();
    scroller_saw();
    (host, clock)
}

/// What the scroller's handler got since the last call.
fn scroller_saw() -> Vec<AxisScroll> {
    SCROLLER_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

fn pad(host: i64, clock: &mut Clock, phase: i32, at: (f32, f32), delta: (f32, f32)) -> bool {
    scroll_over(host, at, phase, delta, clock, NOTHING)
}

/// A trackpad scroll as the shell sends it: a begin with the first move, then each move as an
/// update (the first one again), left open.
fn pad_moves(host: i64, clock: &mut Clock, at: (f32, f32), moves: &[(f32, f32)]) {
    pad(host, clock, SCROLL_BEGIN, at, moves[0]);
    for &delta in moves {
        pad(host, clock, SCROLL_UPDATE, at, delta);
    }
}

fn pad_end(host: i64, clock: &mut Clock, at: (f32, f32), velocity: (f32, f32)) -> bool {
    scroll_over(host, at, SCROLL_END, NOTHING, clock, velocity)
}

/// A swipe to the right of 20 px and then 600 px more: past half the layer's width.
fn long_swipe_right(host: i64, clock: &mut Clock, at: (f32, f32)) {
    pad_moves(host, clock, at, &[(20.0, 0.0), (300.0, 0.0), (300.0, 0.0)]);
}

fn progress(sum_px: f32) -> BackEvent {
    BackEvent::Progress {
        fraction: sum_px / WIDTH_PX,
    }
}

#[test]
fn a_swipe_on_no_scroller_goes_back() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    long_swipe_right(host, &mut clock, BOTTOM);
    pad_end(host, &mut clock, BOTTOM, NOTHING);
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            progress(20.0),
            progress(320.0),
            progress(620.0),
            BackEvent::Invoked,
        ]
    );
    assert!(scroller_saw().is_empty(), "no scroller was asked");
    framebind_host_destroy(host);
}

#[test]
fn a_scroller_at_its_start_lets_back_through() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    long_swipe_right(host, &mut clock, TOP);
    pad_end(host, &mut clock, TOP, NOTHING);
    let seen = recorded();
    assert_eq!(seen.first(), Some(&started_left()), "{seen:?}");
    assert_eq!(seen.last(), Some(&BackEvent::Invoked), "{seen:?}");
    assert_eq!(
        scroller_saw(),
        vec![AxisScroll::Begin { delta_dp: 10.0 }],
        "one begin with its direction, no begin of 0, nothing stretches"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_scrolled_scroller_takes_the_swipe() {
    let (host, mut clock) = swipe_host(true, 100.0, true);
    long_swipe_right(host, &mut clock, TOP);
    pad_end(host, &mut clock, TOP, (400.0, 0.0));
    assert_eq!(recorded(), vec![], "no back event");
    assert_eq!(
        scroller_saw(),
        vec![
            AxisScroll::Begin { delta_dp: 10.0 },
            AxisScroll::Update { delta_dp: 10.0 },
            AxisScroll::Update { delta_dp: 150.0 },
            AxisScroll::Update { delta_dp: 150.0 },
            AxisScroll::End { velocity_dp: 200.0 },
        ],
        "it got every delta"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_leftward_swipe_scrolls_the_scroller() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, TOP, &[(-20.0, 0.0), (-300.0, 0.0)]);
    pad_end(host, &mut clock, TOP, NOTHING);
    assert_eq!(recorded(), vec![], "no forward to go");
    assert_eq!(
        scroller_saw(),
        vec![
            AxisScroll::Begin { delta_dp: -10.0 },
            AxisScroll::Update { delta_dp: -10.0 },
            AxisScroll::Update { delta_dp: -150.0 },
            AxisScroll::End { velocity_dp: 0.0 },
        ]
    );
    framebind_host_destroy(host);
}

/// What a scroller at its start does with a rightward swipe when nothing takes it to Back: it
/// gets the begin, then the begin of 0 that stretches it, then the moves.
fn assert_stretches(host: i64, clock: &mut Clock) {
    pad_moves(host, clock, TOP, &[(20.0, 0.0), (300.0, 0.0)]);
    pad_end(host, clock, TOP, NOTHING);
    assert_eq!(recorded(), vec![], "no back event");
    assert_eq!(
        scroller_saw(),
        vec![
            AxisScroll::Begin { delta_dp: 10.0 },
            AxisScroll::Begin { delta_dp: 0.0 },
            AxisScroll::Update { delta_dp: 10.0 },
            AxisScroll::Update { delta_dp: 150.0 },
            AxisScroll::End { velocity_dp: 0.0 },
        ]
    );
}

#[test]
fn back_off_still_stretches() {
    let (host, mut clock) = swipe_host(false, 0.0, true);
    assert_stretches(host, &mut clock);
    framebind_host_destroy(host);
}

#[test]
fn nothing_to_go_back_to_stretches() {
    let (host, mut clock) = swipe_host(true, 0.0, false);
    assert_stretches(host, &mut clock);
    framebind_host_destroy(host);
}

#[test]
fn a_vertical_swipe_never_goes_back() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    for at in [BOTTOM, TOP] {
        pad_moves(host, &mut clock, at, &[(5.0, 20.0), (5.0, 600.0)]);
        pad_end(host, &mut clock, at, (0.0, 900.0));
    }
    assert_eq!(recorded(), vec![], "no back event");
    assert!(
        scroller_saw().is_empty(),
        "the scroller follows the other axis"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_short_swipe_cancels() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, BOTTOM, &[(20.0, 0.0), (100.0, 0.0)]);
    pad_end(host, &mut clock, BOTTOM, NOTHING);
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            progress(20.0),
            progress(120.0),
            BackEvent::Cancelled
        ]
    );
    framebind_host_destroy(host);
}

#[test]
fn a_fast_flick_goes_back() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, BOTTOM, &[(20.0, 0.0), (60.0, 0.0)]);
    // 1,400 px/s at 2 px per dp is 700 dp/s, over the 500 dp/s of a release.
    pad_end(host, &mut clock, BOTTOM, (1_400.0, 0.0));
    assert_eq!(recorded().last(), Some(&BackEvent::Invoked));
    framebind_host_destroy(host);
}

#[test]
fn the_first_move_counts_once() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad(host, &mut clock, SCROLL_BEGIN, BOTTOM, (100.0, 0.0));
    pad(host, &mut clock, SCROLL_UPDATE, BOTTOM, (100.0, 0.0));
    assert_eq!(
        recorded(),
        vec![started_left(), progress(100.0)],
        "the begin's move is the update's, not added twice"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_cancelled_swipe_cancels() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    long_swipe_right(host, &mut clock, BOTTOM);
    recorded();
    // Past half, with a speed that would go back: a cancel is not an end.
    scroll_over(
        host,
        BOTTOM,
        SCROLL_CANCEL,
        NOTHING,
        &mut clock,
        (1_400.0, 0.0),
    );
    assert_eq!(recorded(), vec![BackEvent::Cancelled]);
    framebind_host_destroy(host);
}

#[test]
fn a_cancel_ends_a_held_scroll_without_velocity() {
    let (host, mut clock) = swipe_host(true, 100.0, true);
    pad_moves(host, &mut clock, TOP, &[(20.0, 0.0), (300.0, 0.0)]);
    scroller_saw();
    scroll_over(
        host,
        TOP,
        SCROLL_CANCEL,
        NOTHING,
        &mut clock,
        (1_400.0, 0.0),
    );
    assert_eq!(
        scroller_saw(),
        vec![AxisScroll::End { velocity_dp: 0.0 }],
        "an end with no velocity, whatever the recognizer still held"
    );
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn a_new_begin_cancels_the_swipe_before_it() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, BOTTOM, &[(20.0, 0.0), (100.0, 0.0)]);
    recorded();
    pad(host, &mut clock, SCROLL_BEGIN, BOTTOM, (20.0, 0.0));
    assert_eq!(recorded(), vec![BackEvent::Cancelled, started_left()]);
    pad(host, &mut clock, SCROLL_UPDATE, BOTTOM, (20.0, 0.0));
    assert_eq!(
        recorded(),
        vec![progress(20.0)],
        "the new swipe starts at 0"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_vertical_begin_ends_a_running_swipe() {
    // A begin is a new gesture: the swipe before it is over, even when the new one is no swipe.
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, BOTTOM, &[(20.0, 0.0), (100.0, 0.0)]);
    recorded();
    pad(host, &mut clock, SCROLL_BEGIN, BOTTOM, (5.0, 20.0));
    assert_eq!(recorded(), vec![BackEvent::Cancelled]);
    pad(host, &mut clock, SCROLL_UPDATE, BOTTOM, (100.0, 0.0));
    pad_end(host, &mut clock, BOTTOM, (1_400.0, 0.0));
    assert_eq!(recorded(), vec![], "and its moves are no swipe's");
    framebind_host_destroy(host);
}

#[test]
fn an_edge_swipe_is_not_moved_by_scroll_updates() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    assert!(framebind_host_back_swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert_eq!(recorded(), vec![started_left()]);
    // A scroll that is not a trackpad Back swipe goes to the scroll routing, not to the pan.
    pad(host, &mut clock, SCROLL_UPDATE, BOTTOM, (100.0, 0.0));
    pad_end(host, &mut clock, BOTTOM, (1_400.0, 0.0));
    assert_eq!(recorded(), vec![], "the pan's swipe was not moved or ended");
    framebind_host_destroy(host);
}

#[test]
fn an_edge_begin_takes_the_swipe_from_the_trackpad() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    pad_moves(host, &mut clock, BOTTOM, &[(20.0, 0.0)]);
    assert!(framebind_host_back_swipe(host, SWIPE_BEGIN, 0.0, 0.0));
    assert_eq!(
        recorded(),
        vec![
            started_left(),
            progress(20.0),
            BackEvent::Cancelled,
            started_left()
        ],
        "the trackpad swipe ended and the pan's began"
    );
    // The pan's swipe moves through `back_swipe` only.
    pad(host, &mut clock, SCROLL_UPDATE, BOTTOM, (100.0, 0.0));
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn trackpad_back_is_off_at_create() {
    let (host, mut clock) = swipe_host(false, 0.0, true);
    long_swipe_right(host, &mut clock, BOTTOM);
    pad_end(host, &mut clock, BOTTOM, NOTHING);
    assert_eq!(
        recorded(),
        vec![],
        "a host never told has trackpad Back off"
    );
    framebind_host_destroy(host);
}

#[test]
fn trackpad_back_can_be_turned_off_again() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    framebind_host_trackpad_back(host, false);
    long_swipe_right(host, &mut clock, BOTTOM);
    pad_end(host, &mut clock, BOTTOM, NOTHING);
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn trackpad_back_refuses_dead_handles() {
    let (host, mut clock) = swipe_host(false, 0.0, true);
    let gone = new_host();
    framebind_host_destroy(gone);
    framebind_host_trackpad_back(0, true);
    framebind_host_trackpad_back(gone, true);
    long_swipe_right(host, &mut clock, BOTTOM);
    assert_eq!(recorded(), vec![], "the live host's setting did not change");
    framebind_host_destroy(host);
}

#[test]
fn a_wheel_step_never_goes_back() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    for delta in [(20.0, 0.0), (600.0, 0.0)] {
        pad(host, &mut clock, SCROLL_STEP, BOTTOM, delta);
    }
    assert_eq!(recorded(), vec![]);
    // A step over the scroller is the scroller's, as before.
    pad(host, &mut clock, SCROLL_STEP, TOP, (20.0, 0.0));
    assert_eq!(scroller_saw(), vec![AxisScroll::Step { delta_dp: 10.0 }]);
    assert_eq!(recorded(), vec![]);
    framebind_host_destroy(host);
}

#[test]
fn a_begin_huge_in_dp_starts_no_swipe() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    // At a quarter of a pixel per dp, `f32::MAX` px is infinite in dp.
    assert!(framebind_host_config(host, 0.25, 1.0, 0, false));
    let at = (10.0, 10.0);
    assert!(!pad(host, &mut clock, SCROLL_BEGIN, at, (f32::MAX, 0.0)));
    assert_eq!(recorded(), vec![], "no swipe started");
    pad(host, &mut clock, SCROLL_UPDATE, at, (20.0, 0.0));
    pad_end(host, &mut clock, at, NOTHING);
    assert_eq!(recorded(), vec![], "and nothing runs after it");
    assert!(scroller_saw().is_empty(), "nothing is held either");
    framebind_host_destroy(host);
}

#[test]
fn a_move_huge_in_dp_is_refused() {
    let (host, mut clock) = swipe_host(true, 0.0, true);
    assert!(framebind_host_config(host, 0.25, 1.0, 0, false));
    pad(host, &mut clock, SCROLL_BEGIN, BOTTOM, (20.0, 0.0));
    assert_eq!(recorded(), vec![started_left()]);
    // Finite in px, infinite in dp at a quarter of a pixel per dp: no move, no end.
    assert!(!pad(
        host,
        &mut clock,
        SCROLL_UPDATE,
        BOTTOM,
        (f32::MAX, 0.0)
    ));
    assert!(!pad_end(host, &mut clock, BOTTOM, (f32::MAX, 0.0)));
    assert_eq!(recorded(), vec![], "the swipe was neither moved nor ended");
    pad_end(host, &mut clock, BOTTOM, NOTHING);
    assert_eq!(
        recorded(),
        vec![BackEvent::Cancelled],
        "a plain end still ends it"
    );
    framebind_host_destroy(host);
}

#[test]
fn the_list_page_swipes_back_on_the_gallery() {
    let (host, mut clock) = list_host();
    framebind_host_trackpad_back(host, true);
    // A vertical scroll moves the List and never goes back.
    let top = first_row(host);
    trackpad_moves(host, -30.0, 10, &mut clock);
    scroll(host, SCROLL_END, (0.0, 0.0), (0.0, 0.0), &mut clock);
    settle(host, &mut clock);
    assert!(first_row(host) > top, "the List scrolled");
    assert!(shows(host, "Back"), "and stayed on its page");
    // A horizontal one goes Home.
    pad_moves(
        host,
        &mut clock,
        LIST_AT,
        &[(20.0, 0.0), (300.0, 0.0), (300.0, 0.0)],
    );
    pad_end(host, &mut clock, LIST_AT, NOTHING);
    settle(host, &mut clock);
    assert!(!shows(host, "Back"), "the List page is gone");
    assert!(shows(host, "List"), "Home shows its List card");
    framebind_host_destroy(host);
}

#[test]
fn a_swipe_update_adds_no_heap_over_back() {
    let (host, mut clock) = list_host();
    framebind_host_trackpad_back(host, true);
    pad(host, &mut clock, SCROLL_BEGIN, LIST_AT, (10.0, 0.0));
    // Warm up: the first events build the navigator's gesture and size its buffers.
    for _ in 0..4 {
        assert!(pad(host, &mut clock, SCROLL_UPDATE, LIST_AT, (10.0, 0.0)));
        framebind_host_frame(host, clock.next());
    }
    let through_export = heap::ops_here(|| {
        assert!(pad(host, &mut clock, SCROLL_UPDATE, LIST_AT, (10.0, 0.0)));
    });
    framebind_host_frame(host, clock.next());
    let fraction = 60.0 / WIDTH_PX;
    let mut held = host_of(host).expect("a live host");
    let through_core = heap::ops_here(|| {
        assert!(
            held.core_mut()
                .back(BACK_PROGRESS, fraction, EDGE_NONE, &mut NoAccent)
        );
    });
    drop(held);
    assert!(
        through_core > 0,
        "a Progress allocates, so counts can differ"
    );
    assert_eq!(through_export, through_core, "the swipe adds nothing");
    scroll_over(host, LIST_AT, SCROLL_CANCEL, NOTHING, &mut clock, NOTHING);
    framebind_host_destroy(host);
}

#[test]
fn an_offered_begin_adds_no_heap_over_scroll_input() {
    // A begin the scroller takes with its direction, through the export (which offers it) and
    // through `scroll_input` on an app of the same shape.
    let begin_through_export = || {
        let (host, mut clock) = swipe_host(true, 100.0, true);
        pad(host, &mut clock, SCROLL_BEGIN, TOP, (20.0, 0.0));
        pad_end(host, &mut clock, TOP, NOTHING);
        scroller_saw();
        SCROLLER_EVENTS.with(|events| events.borrow_mut().reserve(16));
        let ops = heap::ops_here(|| {
            pad(host, &mut clock, SCROLL_BEGIN, TOP, (20.0, 0.0));
        });
        framebind_host_destroy(host);
        ops
    };
    let begin_through_core = || {
        let (host, mut clock) = swipe_host(true, 100.0, true);
        pad(host, &mut clock, SCROLL_BEGIN, TOP, (20.0, 0.0));
        pad_end(host, &mut clock, TOP, NOTHING);
        scroller_saw();
        SCROLLER_EVENTS.with(|events| events.borrow_mut().reserve(16));
        let time = clock.next();
        let input = framebind_core::ScrollInput::new(
            TOP.0,
            TOP.1,
            20.0,
            0.0,
            time,
            framebind_core::ScrollInputPhase::Begin,
        );
        let mut held = host_of(host).expect("a live host");
        let ops = heap::ops_here(|| {
            held.core_mut().app_mut().scroll_input(input);
        });
        drop(held);
        framebind_host_destroy(host);
        ops
    };
    assert_eq!(begin_through_export(), begin_through_core());
}

#[test]
fn a_finished_swipe_wants_no_frame() {
    let (host, mut clock) = list_host();
    framebind_host_trackpad_back(host, true);
    long_swipe_right(host, &mut clock, LIST_AT);
    pad_end(host, &mut clock, LIST_AT, NOTHING);
    settle(host, &mut clock);
    assert!(!shows(host, "Back"), "the swipe went back");
    assert!(!frame_due(host), "no frame is due");
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "and no timer");
    framebind_host_destroy(host);
}
