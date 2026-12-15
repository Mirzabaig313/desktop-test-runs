//! The scroll phase a listener hears (`ScrollView::on_phase`, `VirtualList::on_phase`): one
//! call per change, after the event or frame that made it, never one per frame.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, FlingConfig, FlingCurve, FlingState, LayoutStyle, PlatformRequest,
    PointerEvent, PointerPhase, Signal, View, signal,
};
use framebind_test::{FRAME_NS, TestApp, heap};

use super::super::phase::{MAX_PHASE_TELLS, PhaseReport};
use super::{Log, list_row};
use crate::{ScrollPhase, scroll_view, virtual_list};

/// Physical pixels per dp of a `TestApp` made with the defaults.
const SCALE: f32 = 2.75;
/// Across the list, in dp: where every touch goes down.
pub(super) const ACROSS_DP: f32 = 200.0;

/// The phases a listener heard, in order.
pub(super) type Heard = Rc<RefCell<Vec<ScrollPhase>>>;

/// A scroll view over rows of 100 dp filling the screen, its offset, and the phases its
/// listener heard (none set when it has no listener).
struct Phased {
    app: TestApp,
    offset: Signal<f32>,
    heard: Heard,
}

/// What a [`Phased`] view is built with.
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

    /// Writes the offset from outside: a jump.
    fn jump(&mut self, to: f32) {
        let offset = self.offset;
        self.app.update(|| offset.set(to));
    }

    /// A touch at `y_dp` (dp from the top), now.
    fn touch(&mut self, phase: PointerPhase, y_dp: f32) {
        touch(&mut self.app, phase, y_dp);
    }

    /// Down at `from` dp, then five moves of `step` dp up the screen (the content goes towards
    /// its end) one frame apart, a frame after each, and the lift at the last one: a release at
    /// `step` dp per frame. The first move claims the pan.
    fn flick(&mut self, from: f32, step: f32) {
        flick(&mut self.app, from, step);
    }
}

/// A touch at `y_dp` (dp from the top), at the app's clock.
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

/// See [`Phased::flick`].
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
    // 1,200 dp of rows in an 873 dp viewport: the flick's drag stays in range, and its fling
    // reaches the end and bounces.
    let mut p = Phased::new(Setup::new(12, FlingCurve::Spline));
    p.flick(600.0, 40.0);
    p.app.settle();
    assert_eq!(p.heard(), [Dragging, Flinging, Bouncing, Idle]);
    // A release past the start springs back with no fling.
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

/// The touch that stops a fling holds the content, as Compose's drag starts at once on a
/// scrolling list: `Dragging` at the down, `Idle` after a lift with no drag. On every curve, the
/// host's glide too.
#[test]
fn touch_stopping_fling_reports_dragging_then_idle() {
    for curve in [FlingCurve::Spline, FlingCurve::Decay, FlingCurve::Host] {
        let mut p = Phased::new(Setup::new(40, curve));
        p.flick(600.0, 20.0);
        if curve == FlingCurve::Host {
            // The host's report keeps the glide going, as the platform's scroller does.
            let id = the_host_fling(&mut p.app);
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

/// The touch that stops a fling and then pans: the claim tells nothing (the phase is already
/// `Dragging`), and the release flings or rests as any drag's does.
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

/// A touch on content at rest tells nothing, down or up: no motion stopped, no drag claimed.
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

/// A trackpad scroll's begin on a fling tells `Dragging`, as a touch's down does, and its end
/// with no speed `Idle`, as a lift does.
#[test]
fn trackpad_begin_on_fling_agrees_with_touch() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Spline));
    p.flick(600.0, 20.0);
    p.app.frames(3);
    p.app
        .trackpad_scroll((ACROSS_DP, 400.0), &[(0.0, -5.0)], (0.0, 0.0));
    assert_eq!(p.heard(), [Dragging, Flinging, Dragging, Idle]);
}

/// A touch during a bounce holds the content past the edge, as a Compose list catches its
/// overscroll: `Dragging` at the down. The lift lets go there, and the bounce springs back.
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

/// The id of the one fling the view asked the host for.
pub(super) fn the_host_fling(app: &mut TestApp) -> framebind_core::FlingId {
    let ids: Vec<_> = app
        .app_mut()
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

/// Under `FlingCurve::Host` the content glides on the host's reports: `Flinging` until the
/// report that says the fling finished.
#[test]
fn host_glide_reports_flinging_until_finished() {
    let mut p = Phased::new(Setup::new(40, FlingCurve::Host));
    p.flick(600.0, 20.0);
    let id = the_host_fling(&mut p.app);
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

/// Many moves and many fling frames, one call per change; a jump that stops a fling is one
/// more change, a jump or a wheel step at rest none.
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

/// The heap operations of the fifth frame of the same fling, with a listener and without.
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

/// A view's offset, and a signal its listener reads.
type OffsetAndOther = (Signal<f32>, Signal<u32>);

/// The listener runs untracked: what it reads does not subscribe the jump effect that told it,
/// so a later write of that signal is no jump. Tracked, the effect would run again on that
/// write (before the next write of the offset drops what it read) and jump, ending the drag.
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
    // The jump effect tells `Idle`, calling the listener.
    app.update(|| offset.set(100.0));
    assert_eq!(heard.borrow().last(), Some(&Idle));
    // A pan's claim moves nothing, so the offset is not written before `other` is.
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
        // Empty rows: the list's phases are its scroll view's, whatever the rows hold.
        virtual_list(|| 1_000, 100.0, |_| |cx: &mut BuildCx| cx.element())
            .on_phase(move |p| h.borrow_mut().push(p))
    });
    flick(&mut app, 600.0, 20.0);
    app.settle();
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
}

/// A listener that changes the scroll hears that change after it returns, once: the tell made
/// from inside it waits for the one running.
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
            // A stop from inside the listener, as a jump it makes would be.
            s.set(Idle);
            again.get().expect("set below").tell(|| s.get());
        }
    }))));
    assert!(slot.set(report.clone()).is_ok(), "set once");
    state.set(Flinging);
    app.update(|| report.tell(|| state.get()));
    assert_eq!(*heard.borrow(), [Flinging, Idle]);
}

/// A listener that jumps when it hears `Flinging` stops the fling it heard of, and hears that
/// stop once, after it returns.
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
    // The jump repaints once, then nothing moves.
    app.settle();
    assert_eq!(*heard.borrow(), [Dragging, Flinging, Idle]);
    app.assert_at_rest();
}

/// A listener that changes the phase each time it is called is told [`MAX_PHASE_TELLS`] times
/// per tell, then the tell returns with one `ScrollPhaseLoop` warning; the next tell goes on
/// from the phase told last, and warns no more.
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
    // Told last: `Idle`, and the state now reads `Flinging`, which the next tell tells first.
    assert_eq!(heard.borrow().last(), Some(&Idle));
    app.update(|| report.tell(|| state.get()));
    assert_eq!(heard.borrow()[told], Flinging);
    assert_eq!(heard.borrow().len(), 2 * told);
    assert!(app.app_mut().take_warnings().is_empty(), "warned once");
}

/// A wheel step that moves the content stops a fling and tells `Idle`, as the reference says.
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

/// An accessibility page during a fling jumps a page, stops the fling and tells `Idle`.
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

/// A focused field's caret, flung out of view, is revealed when the field asks (it is typed
/// in): the reveal jumps, stops the fling and tells `Idle`.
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
    // Focus the field (from 100 dp down), then fling it out of view.
    app.tap_at(ACROSS_DP, 120.0);
    app.settle();
    flick(&mut app, 700.0, 40.0);
    app.frames(2);
    let flung = app.update(|| offset.get_untracked());
    // The field (a 44 dp box at 100 dp) is above the viewport.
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

/// A caret reveal asked while a finger holds the content (it stopped a fling) waits, as during a
/// drag: the content stays under the finger. The lift lets go and asks again, and the caret is
/// revealed then.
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

/// `dp` of space in a vertical scroll view.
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

/// The outer and the inner views' offsets and the phases each heard.
type Nested = (Signal<f32>, Heard, Heard);

/// An outer scroll view over a 300 dp inner one of 10 rows, then 20 rows; each tells its
/// phases to its own list.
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

/// In nested views only the view whose motion changes tells: a touch on the inner view stops
/// the outer one's fling and holds it (the outer tells `Dragging`, the inner, at rest, nothing);
/// the inner pan's claim ends the outer hold (`Idle`) and alone tells `Dragging`.
#[test]
fn nested_views_tell_only_their_own_changes() {
    let (mut app, (outer, heard_outer, heard_inner)) = nested();
    // A gentle flick on the rows below the inner view flings the outer one a little.
    flick(&mut app, 700.0, 10.0);
    app.frames(2);
    assert_eq!(*heard_outer.borrow(), [Dragging, Flinging]);
    assert_eq!(*heard_inner.borrow(), [], "the inner view did not move");
    let o = app.update(|| outer.get_untracked());
    assert!(o < 200.0, "the inner view still shows: {o}");
    // The inner view shows from -o to 300 - o: touch its middle.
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
