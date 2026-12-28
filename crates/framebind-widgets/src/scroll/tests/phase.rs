use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use framebind_core::{
    App, BuildCx, Dimension, FlingConfig, FlingCurve, FlingState, LayoutStyle, PlatformRequest,
    PointerEvent, PointerPhase, Signal, View, signal,
};
use framebind_test::{FRAME_NS, TestApp, heap};

use super::super::phase::{MAX_PHASE_TELLS, PhaseReport};
use super::{Log, list_row};
use crate::{ScrollPhase, scroll_view, virtual_list};

/// Physical pixels per dp in a `TestApp`.
const SCALE: f32 = 2.75;
/// Where every touch goes down across the list, in dp.
pub(super) const ACROSS_DP: f32 = 200.0;

pub(super) type Heard = Rc<RefCell<Vec<ScrollPhase>>>;

/// A scroll view over rows of 100 dp, and what its listener heard.
struct Phased {
    app: TestApp,
    offset: Signal<f32>,
    heard: Heard,
}

#[derive(Clone, Copy)]
struct Setup {
    rows: usize,
    curve: FlingCurve,
    listens: bool,
}

impl Setup {
    fn new(rows: usize, curve: FlingCurve) -> Setup {
        Setup {
            rows,
            curve,
            listens: true,
        }
    }
}

impl Phased {
    fn new(setup: Setup) -> Phased {
        let heard = Heard::default();
        let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
        let (keep, h) = (slot.clone(), heard.clone());
        let log = Log::default();
        let mut app = TestApp::new(move || {
            let offset = signal(0.0_f32);
            keep.set(Some(offset));
            let rows: Vec<_> = (0..setup.rows).map(|i| list_row(i, &log, false)).collect();
            let view = scroll_view(rows).offset(offset);
            if setup.listens {
                view.on_phase(move |p| h.borrow_mut().push(p))
            } else {
                view
            }
        });
        app.app_mut()
            .set_fling_config(FlingConfig::new(setup.curve, 20.0, 8_000.0));
        Phased {
            app,
            offset: slot.get().expect("built"),
            heard,
        }
    }

    fn heard(&self) -> Vec<ScrollPhase> {
        self.heard.borrow().clone()
    }

    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    fn jump(&mut self, to: f32) {
        let offset = self.offset;
        self.app.update(|| offset.set(to));
    }

    fn touch(&mut self, phase: PointerPhase, y_dp: f32) {
        touch(&mut self.app, phase, y_dp);
    }

    /// Five moves of `step` dp up the screen, a frame apart. The first one claims the pan.
    fn flick(&mut self, from: f32, step: f32) {
        flick(&mut self.app, from, step);
    }
}

/// At `y_dp` from the top, at the app's clock.
pub(super) fn touch(app: &mut TestApp, phase: PointerPhase, y_dp: f32) {
    let at = app.now_ns();
    app.app_mut().pointer(PointerEvent::touch(
        phase,
        0,
        ACROSS_DP * SCALE,
        y_dp * SCALE,
        at,
    ));
}

pub(super) fn flick(app: &mut TestApp, from: f32, step: f32) {
    touch(app, PointerPhase::Down, from);
    let mut at = from;
    for _ in 0..5 {
        at -= step;
        touch(app, PointerPhase::Move, at);
        app.frame();
    }
    touch(app, PointerPhase::Up, at);
}

use ScrollPhase::{Bouncing, Dragging, Flinging, Idle};

#[test]
fn drag_then_release_reports_dragging_then_idle() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.touch(PointerPhase::Down, 600.0);
    assert_eq!(p.heard(), [], "a touch alone moves nothing");
    p.touch(PointerPhase::Move, 580.0);
    assert_eq!(p.heard(), [Dragging], "the pan claims");
    p.app.frame();
    p.touch(PointerPhase::Move, 560.0);
    p.app.frame();
    p.app.advance_ms(200);
    p.touch(PointerPhase::Up, 560.0);
    assert_eq!(p.heard(), [Dragging, Idle], "released with no speed");
    assert_eq!(p.offset(), 20.0, "dragged from the claim");
    p.app.assert_at_rest();
}

#[test]
fn fling_reports_flinging_then_idle() {
    for curve in [FlingCurve::Spline, FlingCurve::Decay] {
        let mut p = Phased::new(Setup::new(40, curve));
        p.flick(600.0, 20.0);
        assert_eq!(p.heard(), [Dragging, Flinging], "{curve:?}: released");
        let released = p.offset();
        p.app.settle();
        assert!(p.offset() > released, "{curve:?}: it flung");
        assert_eq!(p.heard(), [Dragging, Flinging, Idle], "{curve:?}");
        p.app.assert_at_rest();
    }
}

#[test]
fn fling_into_edge_reports_bouncing_then_idle() {
    // The drag stays in range, and the fling reaches the end.
    let mut p = Phased::new(Setup::new(12, FlingCurve::Spline));
    p.flick(600.0, 40.0);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Bouncing, Idle]);
    let mut p = Phased::new(Setup::new(10, FlingCurve::Spline));
    p.touch(PointerPhase::Down, 300.0);
    p.touch(PointerPhase::Move, 320.0);
    p.app.frame();
    p.touch(PointerPhase::Move, 400.0);
    p.app.frame();
    p.app.advance_ms(200);
    p.touch(PointerPhase::Up, 400.0);
    assert!(p.offset() < 0.0, "pulled past the start");
    assert_eq!(p.heard(), [Dragging, Bouncing]);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Bouncing, Idle]);
    p.app.assert_at_rest();
}

#[test]
fn touch_stopping_fling_reports_dragging_then_idle() {
    for curve in [FlingCurve::Spline, FlingCurve::Decay, FlingCurve::Host] {
        let mut p = Phased::new(Setup::new(40, curve));
        p.flick(600.0, 20.0);
        if curve == FlingCurve::Host {
            // The host's report keeps the glide going.
            let id = the_host_fling(p.app.app_mut());
            let at = p.app.now_ns() + FRAME_NS;
            p.app
                .app_mut()
                .report_fling(id, 30.0, 800.0, FlingState::Moving, at);
            assert!(p.app.frame(), "it glides");
        } else {
            p.app.frames(3);
        }
        let held = p.offset();
        p.touch(PointerPhase::Down, 500.0);
        assert_eq!(
            p.heard(),
            [Dragging, Flinging, Dragging],
            "{curve:?}: at the down"
        );
        p.app.frames(3);
        assert_eq!(p.offset(), held, "{curve:?}: the finger holds it");
        p.touch(PointerPhase::Up, 500.0);
        assert_eq!(
            p.heard(),
            [Dragging, Flinging, Dragging, Idle],
            "{curve:?}: at the lift"
        );
        p.app.settle();
        assert_eq!(p.heard(), [Dragging, Flinging, Dragging, Idle], "{curve:?}");
        assert_eq!(p.offset(), held, "{curve:?}: where it stopped");
        p.app.assert_at_rest();
    }
}

#[test]
fn touch_stopping_fling_then_dragging_releases_as_usual() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(3);
    p.flick(500.0, 20.0);
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Dragging, Flinging],
        "flung again"
    );
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Dragging, Flinging, Idle]);

    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(3);
    p.touch(PointerPhase::Down, 500.0);
    p.touch(PointerPhase::Move, 480.0);
    p.app.frame();
    p.touch(PointerPhase::Move, 460.0);
    p.app.frame();
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Dragging],
        "no tell at the claim"
    );
    p.app.advance_ms(200);
    p.touch(PointerPhase::Up, 460.0);
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Dragging, Idle],
        "a slow release"
    );
    p.app.assert_at_rest();
}

#[test]
fn a_touch_at_rest_reports_nothing() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.touch(PointerPhase::Down, 500.0);
    p.app.frame();
    p.touch(PointerPhase::Up, 500.0);
    p.app.settle();
    assert_eq!(p.heard(), []);
    p.app.assert_at_rest();
}

#[test]
fn trackpad_begin_on_fling_agrees_with_touch() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(3);
    p.app
        .trackpad_scroll((ACROSS_DP, 400.0), &[(0.0, -5.0)], (0.0, 0.0));
    assert_eq!(p.heard(), [Dragging, Flinging, Dragging, Idle]);
}

#[test]
fn a_touch_on_a_bounce_holds_it() {
    let mut p = Phased::new(Setup::new(12, FlingCurve::Spline));
    p.flick(600.0, 40.0);
    while !p.heard().contains(&Bouncing) {
        assert!(p.app.frame(), "it reaches the end");
    }
    p.app.frame();
    p.touch(PointerPhase::Down, 500.0);
    assert_eq!(p.heard(), [Dragging, Flinging, Bouncing, Dragging]);
    let held = p.offset();
    p.app.frames(3);
    assert_eq!(p.offset(), held, "held under the finger");
    p.touch(PointerPhase::Up, 500.0);
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Bouncing, Dragging, Bouncing]
    );
    p.app.settle();
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Bouncing, Dragging, Bouncing, Idle]
    );
    assert!(p.offset() < held, "it sprang back to the end");
    p.app.assert_at_rest();
}

#[test]
fn wheel_steps_report_no_phase() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    for _ in 0..3 {
        p.app.wheel((ACROSS_DP, 400.0), (0.0, -40.0));
    }
    assert_eq!(p.offset(), 120.0, "the steps moved it");
    assert_eq!(p.heard(), [], "a step moves at once and rests");
    p.app.assert_at_rest();
}

#[test]
fn trackpad_scroll_reports_dragging_then_flinging() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Decay));
    p.app
        .trackpad_scroll((ACROSS_DP, 400.0), &[(0.0, -20.0); 5], (0.0, -1_000.0));
    assert_eq!(p.heard(), [Dragging, Flinging]);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Idle]);
}

/// The one fling that the view asked the host for.
pub(crate) fn the_host_fling(app: &mut App) -> framebind_core::FlingId {
    let ids: Vec<_> = app
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            PlatformRequest::FlingStart { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 1, "one FlingStart: {ids:?}");
    ids[0]
}

#[test]
fn host_glide_reports_flinging_until_finished() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Host));
    p.flick(600.0, 20.0);
    let id = the_host_fling(p.app.app_mut());
    assert_eq!(p.heard(), [Dragging, Flinging]);
    let start = p.app.now_ns();
    for n in 1..=6 {
        let at = start + i64::from(n) * FRAME_NS;
        p.app
            .app_mut()
            .report_fling(id, 30.0 * n as f32, 800.0, FlingState::Moving, at);
        assert!(p.app.frame(), "frame {n} drawn");
        assert_eq!(p.heard(), [Dragging, Flinging], "frame {n}");
    }
    let at = start + 7 * FRAME_NS;
    p.app
        .app_mut()
        .report_fling(id, 200.0, 0.5, FlingState::Finished, at);
    p.app.frame();
    assert_eq!(p.heard(), [Dragging, Flinging, Idle]);
    p.app.assert_at_rest();
}

#[test]
fn listener_runs_once_per_change_never_per_frame() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.touch(PointerPhase::Down, 700.0);
    for i in 1..=20 {
        p.touch(PointerPhase::Move, 700.0 - 10.0 * i as f32);
        p.app.frame();
    }
    p.touch(PointerPhase::Up, 500.0);
    let mut frames = 0;
    while p.app.frame() && frames < 10 {
        frames += 1;
    }
    assert_eq!(frames, 10, "still flinging");
    assert_eq!(p.heard(), [Dragging, Flinging]);
    p.jump(100.0);
    assert_eq!(p.heard(), [Dragging, Flinging, Idle], "the jump stopped it");
    p.jump(300.0);
    p.app.wheel((ACROSS_DP, 400.0), (0.0, -40.0));
    p.app.settle();
    assert_eq!(
        p.heard(),
        [Dragging, Flinging, Idle],
        "nothing more at rest"
    );
}

#[test]
fn phase_listener_adds_no_heap_to_fling_frames() {
    let mut ops = Vec::new();
    for listens in [true, false] {
        let mut p = Phased::new(Setup {
            listens,
            ..Setup::new(40, FlingCurve::Spline)
        });
        p.flick(600.0, 20.0);
        p.app.frames(4);
        let app = &mut p.app;
        let (drawn, count) = heap::count(|| app.frame());
        assert!(drawn, "mid-fling");
        ops.push(count);
    }
    assert_eq!(ops[0], ops[1], "with a listener, then without: {ops:?}");
}

type OffsetAndOther = (Signal<f32>, Signal<u32>);

/// If the reads were tracked, a later write of the signal would run the jump effect and end the
/// drag.
#[test]
fn what_the_listener_reads_ends_no_drag() {
    let heard = Heard::default();
    let slot: Rc<Cell<Option<OffsetAndOther>>> = Rc::default();
    let (keep, h) = (slot.clone(), heard.clone());
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let (offset, other) = (signal(0.0_f32), signal(0_u32));
        keep.set(Some((offset, other)));
        let rows: Vec<_> = (0..40).map(|i| list_row(i, &log, false)).collect();
        scroll_view(rows).offset(offset).on_phase(move |p| {
            other.get();
            h.borrow_mut().push(p);
        })
    });
    let (offset, other) = slot.get().expect("built");
    flick(&mut app, 600.0, 20.0);
    app.frames(2);
    app.update(|| offset.set(100.0));
    assert_eq!(heard.borrow().last(), Some(&Idle));
    // The claim moves nothing, so the offset is not written before `other`.
    touch(&mut app, PointerPhase::Down, 600.0);
    touch(&mut app, PointerPhase::Move, 580.0);
    assert_eq!(heard.borrow().last(), Some(&Dragging));
    app.update(|| other.set(1));
    assert_eq!(heard.borrow().last(), Some(&Dragging), "still dragging");
    touch(&mut app, PointerPhase::Move, 560.0);
    assert_eq!(
        app.update(|| offset.get_untracked()),
        120.0,
        "the finger moves it"
    );
}

#[test]
fn virtual_list_forwards_its_phases() {
    let heard = Heard::default();
    let h = heard.clone();
    let mut app = TestApp::new(move || {
        virtual_list(|| 1_000, 100.0, |_| |cx: &mut BuildCx| cx.element())
            .on_phase(move |p| h.borrow_mut().push(p))
    });
    flick(&mut app, 600.0, 20.0);
    app.settle();
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
}

#[test]
fn a_change_inside_the_listener_is_told_after() {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
    let state = Rc::new(Cell::new(Idle));
    let heard = Heard::default();
    let slot: Rc<OnceCell<Rc<PhaseReport>>> = Rc::default();
    let (s, h, again) = (state.clone(), heard.clone(), slot.clone());
    let report = Rc::new(PhaseReport::new(Some(Box::new(move |p| {
        h.borrow_mut().push(p);
        if p == Flinging {
            // A stop from inside the listener, as a jump would cause.
            s.set(Idle);
            again.get().expect("set below").tell(|| s.get());
        }
    }))));
    assert!(slot.set(report.clone()).is_ok(), "set once");
    state.set(Flinging);
    app.update(|| report.tell(|| state.get()));
    assert_eq!(*heard.borrow(), [Flinging, Idle]);
}

#[test]
fn a_jump_from_the_listener_is_told_after() {
    let heard = Heard::default();
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let (keep, h) = (slot.clone(), heard.clone());
    let log = Log::default();
    let mut app = TestApp::new(move || {
        let offset = signal(0.0_f32);
        keep.set(Some(offset));
        let rows: Vec<_> = (0..40).map(|i| list_row(i, &log, false)).collect();
        scroll_view(rows).offset(offset).on_phase(move |p| {
            h.borrow_mut().push(p);
            if p == Flinging {
                offset.set(50.0);
            }
        })
    });
    let offset = slot.get().expect("built");
    flick(&mut app, 600.0, 20.0);
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
    assert_eq!(app.update(|| offset.get_untracked()), 50.0, "jumped");
    app.settle();
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
    app.assert_at_rest();
}

#[test]
fn a_listener_flipping_the_phase_is_bounded() {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| cx.element());
    let state = Rc::new(Cell::new(Flinging));
    let heard = Heard::default();
    let (s, h) = (state.clone(), heard.clone());
    let report = PhaseReport::new(Some(Box::new(move |p| {
        h.borrow_mut().push(p);
        s.set(if p == Idle { Flinging } else { Idle });
    })));
    app.update(|| report.tell(|| state.get()));
    let told = heard.borrow().len();
    assert_eq!(told, MAX_PHASE_TELLS as usize, "{:?}", heard.borrow());
    let warnings = app.app_mut().take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(
        (warnings[0].kind, warnings[0].count),
        ("ScrollPhaseLoop", u64::from(MAX_PHASE_TELLS))
    );
    // The state reads `Flinging`, which the next tell reports first.
    assert_eq!(heard.borrow().last(), Some(&Idle));
    app.update(|| report.tell(|| state.get()));
    assert_eq!(heard.borrow()[told], Flinging);
    assert_eq!(heard.borrow().len(), 2 * told);
    assert!(app.app_mut().take_warnings().is_empty(), "warned once");
}

#[test]
fn a_wheel_step_stopping_a_fling_tells_idle() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(2);
    p.app.wheel((ACROSS_DP, 400.0), (0.0, -40.0));
    assert_eq!(p.heard(), [Dragging, Flinging, Idle]);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Idle], "nothing more");
}

#[test]
fn a_page_stopping_a_fling_tells_idle() {
    use framebind_test::accesskit::{Action, ActionRequest, Role, TreeId};
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(2);
    let tree = p.app.app_mut().accessibility_tree();
    let (id, _) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::ScrollView)
        .expect("a scroll view");
    let paged = p.app.app_mut().accessibility_action(ActionRequest {
        action: Action::ScrollDown,
        target_tree: TreeId::ROOT,
        target_node: *id,
        data: None,
    });
    assert!(paged, "it pages");
    assert_eq!(p.heard(), [Dragging, Flinging, Idle]);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Idle], "nothing more");
}

#[test]
fn a_reveal_stopping_a_fling_tells_idle() {
    let heard = Heard::default();
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let (keep, h) = (slot.clone(), heard.clone());
    let mut app = TestApp::new(move || {
        let offset = signal(0.0_f32);
        keep.set(Some(offset));
        let buffer = signal(framebind_core::EditBuffer::new("hello"));
        scroll_view((gap(100.0), crate::text_field(buffer), gap(3_000.0)))
            .offset(offset)
            .on_phase(move |p| h.borrow_mut().push(p))
    });
    let offset = slot.get().expect("built");
    // The field is 100 dp down.
    app.tap_at(ACROSS_DP, 120.0);
    app.settle();
    flick(&mut app, 700.0, 40.0);
    app.frames(2);
    let flung = app.update(|| offset.get_untracked());
    // The field is above the viewport.
    assert!(flung > 200.0, "the field is out of view: {flung}");
    assert_eq!(*heard.borrow(), [Dragging, Flinging]);
    assert!(app.app_mut().ime_edit(framebind_core::ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    }));
    app.frames(2);
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
    assert!(app.update(|| offset.get_untracked()) < 100.0, "revealed");
}

#[test]
fn a_reveal_during_a_hold_waits_for_the_lift() {
    let heard = Heard::default();
    let slot: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let (keep, h) = (slot.clone(), heard.clone());
    let mut app = TestApp::new(move || {
        let offset = signal(0.0_f32);
        keep.set(Some(offset));
        let buffer = signal(framebind_core::EditBuffer::new("hello"));
        scroll_view((gap(100.0), crate::text_field(buffer), gap(3_000.0)))
            .offset(offset)
            .on_phase(move |p| h.borrow_mut().push(p))
    });
    let offset = slot.get().expect("built");
    app.tap_at(ACROSS_DP, 120.0);
    app.settle();
    flick(&mut app, 700.0, 40.0);
    app.frames(2);
    touch(&mut app, PointerPhase::Down, 500.0);
    let held = app.update(|| offset.get_untracked());
    assert!(held > 200.0, "the field is out of view: {held}");
    assert!(app.app_mut().ime_edit(framebind_core::ImeEdit::Commit {
        text: "!".to_owned(),
        cursor: 1,
    }));
    app.frames(2);
    assert_eq!(
        app.update(|| offset.get_untracked()),
        held,
        "held under the finger"
    );
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Dragging]);
    touch(&mut app, PointerPhase::Up, 500.0);
    app.frames(2);
    assert!(
        app.update(|| offset.get_untracked()) < 100.0,
        "revealed at the lift"
    );
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Dragging, Idle]);
}

pub(super) fn gap(dp: f32) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

/// The outer offset, and the phases that the outer and the inner view reported.
type Nested = (Signal<f32>, Heard, Heard);

/// A 300 dp view of 10 rows inside another with 20 more rows.
fn nested() -> (TestApp, Nested) {
    let slot: Rc<RefCell<Option<Nested>>> = Rc::default();
    let keep = slot.clone();
    let log = Log::default();
    let app = TestApp::new(move || {
        let outer = signal(0.0_f32);
        let (heard_outer, heard_inner) = (Heard::default(), Heard::default());
        *keep.borrow_mut() = Some((outer, heard_outer.clone(), heard_inner.clone()));
        let top: Vec<_> = (0..10).map(|i| list_row(i, &log, false)).collect();
        let below: Vec<_> = (0..20).map(|i| list_row(i, &log, false)).collect();
        let inner = scroll_view(top)
            .extent(300.0)
            .on_phase(move |p| heard_inner.borrow_mut().push(p));
        scroll_view((inner, crate::column(below)))
            .offset(outer)
            .on_phase(move |p| heard_outer.borrow_mut().push(p))
    });
    let made = slot.borrow_mut().take().expect("built");
    (app, made)
}

#[test]
fn nested_views_tell_only_their_own_changes() {
    let (mut app, (outer, heard_outer, heard_inner)) = nested();
    flick(&mut app, 700.0, 10.0);
    app.frames(2);
    assert_eq!(*heard_outer.borrow(), [Dragging, Flinging]);
    assert_eq!(*heard_inner.borrow(), [], "the inner view did not move");
    let o = app.update(|| outer.get_untracked());
    assert!(o < 200.0, "the inner view still shows: {o}");
    // The inner view shows from -o to 300 - o.
    let on_inner = (300.0 - o) / 2.0;
    touch(&mut app, PointerPhase::Down, on_inner);
    assert_eq!(*heard_outer.borrow(), [Dragging, Flinging, Dragging]);
    assert_eq!(*heard_inner.borrow(), []);
    touch(&mut app, PointerPhase::Move, on_inner - 20.0);
    assert_eq!(*heard_inner.borrow(), [Dragging], "the inner pan claims");
    assert_eq!(*heard_outer.borrow(), [Dragging, Flinging, Dragging, Idle]);
    app.advance_ms(200);
    touch(&mut app, PointerPhase::Up, on_inner - 20.0);
    app.settle();
    assert_eq!(*heard_inner.borrow(), [Dragging, Idle]);
    assert_eq!(*heard_outer.borrow(), [Dragging, Flinging, Dragging, Idle]);
    assert_eq!(
        app.update(|| outer.get_untracked()),
        o,
        "the outer view stayed"
    );
}
