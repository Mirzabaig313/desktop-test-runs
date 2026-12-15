//! Wheel steps and trackpad scrolls on a scroll view, through `TestApp`: where a step stops, the
//! drag's rubber band under a trackpad's fingers, the decay after its release, and what the
//! frames cost.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    FlingConfig, FlingCurve, PointerEvent, PointerPhase, ScrollInput, ScrollInputPhase, Signal,
    signal,
};
use framebind_test::{TestApp, heap};

use super::super::rubber;
use super::{Log, list_row};
use crate::{column, scroll_view};

/// The viewport of a `TestApp` made with the defaults: 2400 px at a scale of 2.75, in dp.
const VIEWPORT_DP: f32 = 2400.0 / 2.75;
/// The pointer is over the list, in dp.
const OVER: (f32, f32) = (200.0, 400.0);

/// A list of `rows` rows of 100 dp, filling the screen, and its offset.
struct List {
    app: TestApp,
    offset: Signal<f32>,
}

impl List {
    fn new(rows: usize, curve: FlingCurve) -> List {
        let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
        let keep = slot.clone();
        let log = Log::default();
        let mut app = TestApp::new(move || {
            let offset = signal(0.0_f32);
            keep.set(Some(offset));
            let rows: Vec<_> = (0..rows).map(|i| list_row(i, &log, false)).collect();
            scroll_view(rows).offset(offset)
        });
        app.app_mut()
            .set_fling_config(FlingConfig::new(curve, 20.0, 8_000.0));
        List {
            app,
            offset: slot.get().expect("built"),
        }
    }

    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    /// A scroll input at `OVER` now, with a delta in dp, straight to the app.
    fn send(&mut self, phase: ScrollInputPhase, delta_dp: (f32, f32)) {
        let at = self.app.now_ns();
        send(&mut self.app, at, phase, delta_dp);
    }
}

/// Sends a scroll input at `OVER` with a delta in dp, to the app at `time_ns`.
fn send(app: &mut TestApp, time_ns: i64, phase: ScrollInputPhase, delta_dp: (f32, f32)) {
    let s = 2.75;
    app.app_mut().scroll_input(ScrollInput::new(
        OVER.0 * s,
        OVER.1 * s,
        delta_dp.0 * s,
        delta_dp.1 * s,
        time_ns,
        phase,
    ));
}

#[test]
fn wheel_steps_move_the_list() {
    let mut list = List::new(20, FlingCurve::Spline);
    for _ in 0..3 {
        list.app.wheel(OVER, (0.0, -40.0));
    }
    assert_eq!(list.offset(), 120.0);
    list.app.wheel(OVER, (0.0, 40.0));
    assert_eq!(list.offset(), 80.0, "the other way");
}

#[test]
fn a_wheel_step_does_not_glide() {
    let mut list = List::new(20, FlingCurve::Decay);
    list.app.wheel(OVER, (0.0, -40.0));
    list.app.assert_at_rest();
    assert_eq!(list.offset(), 40.0);
}

/// The offsets of an outer and an inner scroll view.
type Offsets = (Signal<f32>, Signal<f32>);

/// An outer scroll view of a 300 dp inner one over `inner_rows` rows of 100 dp, and 20 rows
/// below it; the offsets of both.
fn nested(inner_rows: usize) -> (TestApp, Signal<f32>, Signal<f32>) {
    let slot: Rc<Cell<Option<Offsets>>> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let app = TestApp::new(move || {
        let (outer, inner) = (signal(0.0_f32), signal(0.0_f32));
        keep.set(Some((outer, inner)));
        let top: Vec<_> = (0..inner_rows).map(|i| list_row(i, &log, false)).collect();
        let below: Vec<_> = (0..20).map(|i| list_row(i, &log, false)).collect();
        let content = (scroll_view(top).offset(inner).extent(300.0), column(below));
        scroll_view(content).offset(outer)
    });
    let (outer, inner) = slot.get().expect("built");
    (app, outer, inner)
}

#[test]
fn wheel_steps_stop_at_the_edge() {
    let (mut app, outer, inner) = nested(10);
    let offsets = |app: &mut TestApp| app.update(|| (outer.get_untracked(), inner.get_untracked()));
    // Over the rows below the inner list: the outer one moves.
    app.wheel((200.0, 600.0), (0.0, -100.0));
    assert_eq!(offsets(&mut app), (100.0, 0.0));
    // Over the inner list, which is at its top: an upward step moves nothing there, is not
    // taken, and the outer list takes it.
    app.wheel((200.0, 100.0), (0.0, 40.0));
    assert_eq!(offsets(&mut app), (60.0, 0.0));
    // A downward step there is the inner list's.
    app.wheel((200.0, 100.0), (0.0, -40.0));
    assert_eq!(offsets(&mut app), (60.0, 40.0));
}

#[test]
fn trackpad_end_flings_the_decay_distance() {
    let mut list = List::new(40, FlingCurve::Decay);
    let drags = [(0.0, -20.0); 5];
    list.app.trackpad_scroll(OVER, &drags, (0.0, -2_000.0));
    let released_at = list.offset();
    assert_eq!(released_at, 100.0, "the drag's own deltas");
    list.app.settle();
    let travelled = list.offset() - released_at;
    let want = 2_000.0 / 1_000.0 / -(0.998_f32.ln());
    assert!(
        (travelled - want).abs() <= 1.0,
        "travelled {travelled} dp, the formula says {want}"
    );
}

#[test]
fn trackpad_past_the_edge_springs_back() {
    let mut list = List::new(20, FlingCurve::Decay);
    let drags = [(0.0, 40.0); 3];
    list.app.trackpad_scroll(OVER, &drags, (0.0, 0.0));
    let shown = list.offset();
    let band = -rubber(120.0, VIEWPORT_DP * 0.25);
    assert!(shown < -40.0, "the content follows, past the top: {shown}");
    assert!(
        (shown - band).abs() < 0.01,
        "resisted: {shown} against {band}"
    );
    list.app.settle();
    assert_eq!(list.offset(), 0.0, "back at the edge");
}

#[test]
fn begin_stops_a_running_fling() {
    let mut list = List::new(20, FlingCurve::Decay);
    list.app.drag((200.0, 600.0), (200.0, 500.0), 6);
    list.app.frames(3);
    let moving = list.offset();
    assert!(moving > 100.0, "the fling moves the list on: {moving}");
    list.app.frames(2);
    let later = list.offset();
    assert!(later > moving, "it still runs: {later}");
    list.send(ScrollInputPhase::Begin, (0.0, -1.0));
    list.app.frames(5);
    assert_eq!(list.offset(), later, "stopped at the Begin");
}

#[test]
fn a_settled_list_wants_no_frame() {
    let mut list = List::new(40, FlingCurve::Decay);
    list.app
        .trackpad_scroll(OVER, &[(0.0, -20.0); 5], (0.0, -2_000.0));
    list.app.settle();
    list.app.assert_at_rest();
    list.app.assert_steady();
}

#[test]
fn a_short_view_passes_its_scrolls() {
    // Three rows fill the inner view's 300 dp: it has no range, so the outer list gets a
    // trackpad scroll and a step over it.
    let (mut app, outer, inner) = nested(3);
    let offsets = |app: &mut TestApp| app.update(|| (outer.get_untracked(), inner.get_untracked()));
    app.trackpad_scroll((200.0, 100.0), &[(0.0, -20.0); 5], (0.0, 0.0));
    assert_eq!(offsets(&mut app), (100.0, 0.0));
    app.wheel((200.0, 100.0), (0.0, -40.0));
    assert_eq!(offsets(&mut app), (140.0, 0.0));
}

#[test]
fn a_begin_at_an_edge_chains_to_the_page() {
    // The page is scrolled to 100 and the inner list is at its top: a pull down moves content
    // down, which the inner list cannot do, so the page takes the whole scroll.
    let (mut app, outer, inner) = nested(10);
    let offsets = |app: &mut TestApp| app.update(|| (outer.get_untracked(), inner.get_untracked()));
    app.wheel((200.0, 600.0), (0.0, -100.0));
    assert_eq!(offsets(&mut app), (100.0, 0.0));
    app.trackpad_scroll((200.0, 100.0), &[(0.0, 20.0); 3], (0.0, 0.0));
    assert_eq!(
        offsets(&mut app),
        (40.0, 0.0),
        "the page moved, the list did not"
    );
    // The other way the inner list has content, and it takes the scroll.
    app.trackpad_scroll((200.0, 100.0), &[(0.0, -20.0); 3], (0.0, 0.0));
    assert_eq!(offsets(&mut app), (40.0, 60.0));
}

#[test]
fn both_lists_at_the_top_stretch_the_page() {
    let (mut app, outer, inner) = nested(10);
    let offsets = |app: &mut TestApp| app.update(|| (outer.get_untracked(), inner.get_untracked()));
    app.trackpad_scroll((200.0, 100.0), &[(0.0, 30.0); 4], (0.0, 0.0));
    let (page, list) = offsets(&mut app);
    assert!(page < -20.0, "the page stretches past its top: {page}");
    assert_eq!(list, 0.0, "the list does not");
    app.settle();
    assert_eq!(offsets(&mut app), (0.0, 0.0), "the page springs back");
}

#[test]
fn a_list_in_a_page_that_fits_stretches() {
    // The page's content is the list alone, 300 dp in an 872 dp page: the page has nothing to
    // scroll, so a pull at the list's top reaches the list, which stretches.
    let slot: Rc<Cell<Option<Offsets>>> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let (page, list) = (signal(0.0_f32), signal(0.0_f32));
        keep.set(Some((page, list)));
        let rows: Vec<_> = (0..10).map(|i| list_row(i, &log, false)).collect();
        scroll_view((scroll_view(rows).offset(list).extent(300.0),)).offset(page)
    });
    let (page, list) = slot.get().expect("built");
    let offsets = |app: &mut TestApp| app.update(|| (page.get_untracked(), list.get_untracked()));
    app.trackpad_scroll((200.0, 100.0), &[(0.0, 30.0); 4], (0.0, 0.0));
    let (page_at, list_at) = offsets(&mut app);
    assert_eq!(page_at, 0.0, "the page has nothing to scroll");
    assert!(
        list_at < -20.0,
        "the list stretches past its top: {list_at}"
    );
    app.settle();
    assert_eq!(offsets(&mut app), (0.0, 0.0), "and springs back");
}

#[test]
fn a_list_that_fits_takes_no_trackpad_scroll() {
    let mut list = List::new(3, FlingCurve::Decay);
    list.app
        .trackpad_scroll(OVER, &[(0.0, 30.0), (0.0, -30.0)], (0.0, -2_000.0));
    list.app.settle();
    assert_eq!(list.offset(), 0.0, "no stretch and no fling");
}

#[test]
fn an_end_with_no_velocity_does_not_fling() {
    let mut list = List::new(20, FlingCurve::Decay);
    list.app
        .trackpad_scroll(OVER, &[(0.0, -20.0); 5], (0.0, 0.0));
    let at = list.offset();
    list.app.assert_at_rest();
    assert_eq!(list.offset(), at);
}

#[test]
fn a_step_at_the_end_is_not_taken() {
    let (mut app, outer, inner) = nested(10);
    let offsets = |app: &mut TestApp| app.update(|| (outer.get_untracked(), inner.get_untracked()));
    // A step far past the end moves the inner list to its end and no further.
    app.wheel((200.0, 100.0), (0.0, -5_000.0));
    assert_eq!(offsets(&mut app), (0.0, 700.0), "clamped to the range");
    // At its end it takes no more, and the outer list does.
    app.wheel((200.0, 100.0), (0.0, -40.0));
    assert_eq!(offsets(&mut app), (40.0, 700.0));
}

#[test]
fn a_wheel_step_stops_a_fling() {
    let mut list = List::new(20, FlingCurve::Decay);
    list.app
        .trackpad_scroll(OVER, &[(0.0, -20.0); 5], (0.0, -2_000.0));
    list.app.frames(3);
    let flinging = list.offset();
    list.send(ScrollInputPhase::Step, (0.0, -10.0));
    list.app.settle();
    assert_eq!(
        list.offset(),
        flinging + 10.0,
        "the step moved it and ended the fling"
    );
}

#[test]
fn a_step_then_a_release_still_decays() {
    let mut list = List::new(40, FlingCurve::Decay);
    list.app.wheel(OVER, (0.0, -40.0));
    list.app
        .trackpad_scroll(OVER, &[(0.0, -20.0); 5], (0.0, -1_000.0));
    let at = list.offset();
    list.app.settle();
    let travelled = list.offset() - at;
    let want = 1_000.0 / 1_000.0 / -(0.998_f32.ln());
    assert!(
        (travelled - want).abs() <= 1.0,
        "{travelled} against {want}"
    );
}

/// The heap operations an update makes: it writes the view's offset signal and the offset it
/// shows, and each write wakes what reads it (a write of a signal with one bound transform
/// costs 10 operations in a `TestApp`, an unwatched write 2, which is `App::update`'s own).
/// A touch move of the same list makes the same number.
const UPDATE_OPS: u64 = 22;

/// The heap operations of each of ten steady updates, and of the frame after each, after a
/// begin and four warm-up updates. The moves are 1 dp, so no row comes into view and the
/// scene keeps its room.
fn counted_updates(list: &mut List) -> Vec<(u64, u64)> {
    let at = list.app.now_ns();
    send(&mut list.app, at, ScrollInputPhase::Begin, (0.0, -1.0));
    let mut ops = Vec::new();
    for n in 0..14 {
        let at = list.app.now_ns();
        let app = &mut list.app;
        let (_, event) = heap::count(|| send(app, at, ScrollInputPhase::Update, (0.0, -1.0)));
        let (_, frame) = heap::count(|| app.frame());
        if n >= 4 {
            ops.push((event, frame));
        }
    }
    ops
}

#[test]
fn a_steady_update_makes_its_pinned_heap_operations() {
    let mut list = List::new(40, FlingCurve::Decay);
    let ops = counted_updates(&mut list);
    assert_eq!(ops, vec![(UPDATE_OPS, 0); 10], "{ops:?}");
}

#[test]
fn a_steady_step_makes_the_same_heap_operations() {
    let mut list = List::new(40, FlingCurve::Decay);
    let mut ops = Vec::new();
    for n in 0..14 {
        let at = list.app.now_ns();
        let app = &mut list.app;
        let (_, event) = heap::count(|| send(app, at, ScrollInputPhase::Step, (0.0, -1.0)));
        let (_, frame) = heap::count(|| app.frame());
        if n >= 4 {
            ops.push((event, frame));
        }
    }
    assert_eq!(ops, vec![(UPDATE_OPS, 0); 10], "{ops:?}");
}

#[test]
fn a_touch_move_makes_the_same_heap_operations() {
    // A drag with a finger, in the same list: its move and the frame after it cost what an
    // update does.
    let mut list = List::new(40, FlingCurve::Decay);
    let touch = |list: &mut List, phase, y_dp: f32| {
        let at = list.app.now_ns();
        let (x, y) = (200.0 * 2.75, y_dp * 2.75);
        let app = &mut list.app;
        heap::count(|| {
            app.app_mut()
                .pointer(PointerEvent::touch(phase, 0, x, y, at))
        })
        .1
    };
    touch(&mut list, PointerPhase::Down, 600.0);
    let mut y = 600.0;
    let mut ops = Vec::new();
    for n in 0..16 {
        // The first move gets past the slop and claims the pan; the rest are 1 dp.
        y -= if n == 0 { 20.0 } else { 1.0 };
        let event = touch(&mut list, PointerPhase::Move, y);
        let app = &mut list.app;
        let (_, frame) = heap::count(|| app.frame());
        if n >= 6 {
            ops.push((event, frame));
        }
    }
    assert_eq!(ops, vec![(UPDATE_OPS, 0); 10], "{ops:?}");
}
