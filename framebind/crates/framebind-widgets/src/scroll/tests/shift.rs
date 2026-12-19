//! A shift of the scroll position that keeps the motion (`Scroll::shift`, and `Scroll::correct`
//! through `ScrollHook`): the offset moves by the shift and every motion goes on from there as if
//! nothing moved, with no stop, no `FlingStop` and no phase told.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, FlingConfig, FlingCurve, FlingId, FlingSample, PlatformRequest,
    PointerPhase, Signal, View, signal,
};
use framebind_test::{FRAME_NS, TestApp, heap};

use super::super::view::tests::fake_report;
use super::super::{LastMove, ScrollHook};
use super::phase::{Heard, flick, the_host_fling, touch};
use super::{FRAME_MS, Log, Scroll, close, list_row, scroll_at};
use crate::{ScrollHandle, ScrollPhase, scroll_view};

use ScrollPhase::{Animating, Bouncing, Dragging, Flinging, Idle};

/// The rows of a [`Rig`], 100 dp each: 20,000 dp of content, so no fling here reaches an end.
const ROWS: usize = 200;
/// The length of those rows.
const CONTENT_DP: f32 = 20_000.0;
/// How far a shifted offset, less the shift, may differ from the unshifted one: `(from + δ) +
/// x` is not bit for bit `(from + x) + δ` in `f32`.
const TOLERANCE_DP: f32 = 0.01;
/// The heap operations of a hook's shift in the middle of a motion: the offset signal and the
/// offset shown are each written in place (see `Shared::publish`), and the readers each write
/// wakes rerun off the heap: none (9 before 2026-12-17, then 4 before 2026-12-18).
/// `Scroll::shift` itself makes none.
const HOOK_SHIFT_OPS: u64 = 0;
/// The speed at which the fake host runs a glide's fling, in dp/s: it ends about 560 dp on.
const GLIDE_DP_S: f32 = 1_200.0;
/// `n` frames, in whole ms (the fake host's clock).
fn frames_ms(n: u32) -> i64 {
    i64::from(n) * FRAME_NS / 1_000_000
}

/// Both curves a host may set. Under `Host` the host runs a release's fling in the foreground.
const CURVES: [FlingCurve; 2] = [FlingCurve::Spline, FlingCurve::Host];

/// A value the root's build hands out to the test.
type Slot<T> = Rc<Cell<Option<T>>>;

/// A scroll view over [`ROWS`] rows filling the screen, with a shift hook and a handle, its
/// offset, and the phases its listener heard.
struct Rig {
    app: TestApp,
    hook: ScrollHook,
    handle: ScrollHandle,
    offset: Signal<f32>,
    heard: Heard,
    /// The app is in the foreground, where the host runs a fling under `Host`.
    foreground: bool,
    /// The content's length in dp as the shifts so far leave it: each is a row above the view
    /// that grew by it.
    content: f32,
}

impl Rig {
    /// The view, flinging on `curve`.
    fn new(curve: FlingCurve) -> Rig {
        let (hook, heard) = (ScrollHook::default(), Heard::default());
        let slot: Slot<(ScrollHandle, Signal<f32>)> = Rc::default();
        let (keep, bound, h) = (slot.clone(), hook.clone(), heard.clone());
        let log = Log::default();
        let mut app = TestApp::new(move || {
            let (handle, offset) = (ScrollHandle::new(), signal(0.0_f32));
            keep.set(Some((handle, offset)));
            let rows: Vec<_> = (0..ROWS).map(|i| list_row(i, &log, false)).collect();
            scroll_view(rows)
                .offset(offset)
                .handle(handle)
                .scroll_hook(bound)
                .on_phase(move |p| h.borrow_mut().push(p))
        });
        app.app_mut()
            .set_fling_config(FlingConfig::new(curve, 20.0, 8_000.0));
        let (handle, offset) = slot.get().expect("built");
        Rig {
            app,
            hook,
            handle,
            offset,
            heard,
            foreground: true,
            content: CONTENT_DP,
        }
    }

    /// Puts the app in the foreground or the background.
    fn set_foreground(&mut self, foreground: bool) {
        self.foreground = foreground;
        self.app.app_mut().set_foreground(foreground);
    }

    /// Shifts the scroll by `delta` dp through the hook, as a list does.
    fn shift(&mut self, delta: f32) {
        let hook = self.hook.clone();
        self.content += delta;
        let content = self.content;
        self.app.update(move || hook.correct(delta, content, None));
    }

    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    fn heard(&self) -> Vec<ScrollPhase> {
        self.heard.borrow().clone()
    }

    /// Every `FlingStop` the view queued since the last take.
    fn fling_stops(&mut self) -> usize {
        self.app
            .app_mut()
            .take_requests()
            .into_iter()
            .filter(|r| matches!(r, PlatformRequest::FlingStop { .. }))
            .count()
    }

    /// A flick (see `phase::flick`); under `Host` in the foreground, the id of the fling the
    /// host runs for it.
    fn flick(&mut self, curve: FlingCurve) -> Option<FlingId> {
        flick(&mut self.app, 600.0, 20.0);
        (curve == FlingCurve::Host && self.foreground).then(|| the_host_fling(self.app.app_mut()))
    }

    /// Frame `n` of a release: the fake host's report first (`fake_report` at [`GLIDE_DP_S`],
    /// `n` frames in) when it runs the fling `host`, except on every third frame, which has
    /// none. Whether another is wanted.
    fn release_frame(&mut self, host: Option<FlingId>, n: u32) -> bool {
        if let Some(id) = host
            && !n.is_multiple_of(3)
        {
            let at = self.app.now_ns() + FRAME_NS;
            let (travelled, speed, state) = fake_report(GLIDE_DP_S, frames_ms(n));
            self.app
                .app_mut()
                .report_fling(id, travelled, speed, state, at);
        }
        self.app.frame()
    }
}

/// Two views flicked the same way on `curve`, one shifted by +37.5 dp at frame 3 and by
/// −12.25 dp at frame 9: frame by frame the shifted offset, less the shifts so far, is the
/// other's, both move on the same frames and both come to rest. `foreground: false` puts the
/// app in the background before the flick, where the host runs no fling.
fn shifted_release_matches_unshifted(curve: FlingCurve, foreground: bool) {
    let (mut shifted, mut plain) = (Rig::new(curve), Rig::new(curve));
    shifted.set_foreground(foreground);
    plain.set_foreground(foreground);
    let host = (shifted.flick(curve), plain.flick(curve));
    assert_eq!(host.0.is_some(), host.1.is_some(), "the same release");
    let mut moved = 0.0;
    for n in 1..=200 {
        let delta = match n {
            3 => 37.5,
            9 => -12.25,
            _ => 0.0,
        };
        if delta != 0.0 {
            shifted.shift(delta);
            moved += delta;
        }
        let more = (
            shifted.release_frame(host.0, n),
            plain.release_frame(host.1, n),
        );
        let (s, p) = (shifted.offset(), plain.offset());
        assert!(
            close(s - moved, p, TOLERANCE_DP),
            "{curve:?} frame {n}: shifted {s} less {moved} against {p}"
        );
        assert_eq!(
            more.0, more.1,
            "{curve:?} frame {n}: both move on, or neither"
        );
        if !more.0 {
            assert!(
                n > 9,
                "{curve:?}: the fling ended at frame {n}, before the shifts"
            );
            assert_eq!(shifted.heard(), plain.heard(), "{curve:?}: the same phases");
            assert_eq!(shifted.fling_stops(), 0, "{curve:?}: no FlingStop");
            shifted.app.assert_at_rest();
            return;
        }
    }
    panic!("{curve:?}: the fling never came to rest");
}

/// A spline fling goes on after a shift as if nothing moved. Under `Host` it is the fling of
/// an app in the background, where the host runs none and the spline flings instead.
#[test]
fn shift_keeps_a_spline_fling_going() {
    shifted_release_matches_unshifted(FlingCurve::Spline, true);
    shifted_release_matches_unshifted(FlingCurve::Host, false);
}

/// A glide on the host's fling goes on after a shift: the host's distance is the same, only
/// the base it is added to moves. Through new reports, frames with none, and `Finished`.
#[test]
fn shift_keeps_a_host_glide_going() {
    shifted_release_matches_unshifted(FlingCurve::Host, true);
}

/// A shift queues no `FlingStop` and the content moves on from the shifted offset, on either
/// curve.
#[test]
fn shift_queues_no_fling_stop() {
    // The host's curve first: it is the one with a fling to stop.
    for curve in [FlingCurve::Host, FlingCurve::Spline] {
        let mut r = Rig::new(curve);
        let host = r.flick(curve);
        assert_eq!(host.is_some(), curve == FlingCurve::Host, "{curve:?}");
        for n in 1..=2 {
            r.release_frame(host, n);
        }
        let before = r.offset();
        r.shift(40.0);
        assert_eq!(r.offset(), before + 40.0, "{curve:?}: moved by the shift");
        assert_eq!(r.fling_stops(), 0, "{curve:?}: no FlingStop at the shift");
        assert!(r.release_frame(host, 4), "{curve:?}: still moving");
        assert!(
            r.offset() > before + 40.0,
            "{curve:?}: on from the shifted offset"
        );
        assert_eq!(r.fling_stops(), 0, "{curve:?}: none at the next frame");
        assert_eq!(r.heard(), [Dragging, Flinging], "{curve:?}");
    }
}

/// Mid-drag, the finger keeps the content it holds: after a shift of δ, a move of the finger
/// moves the offset from the shifted one, and the release flings as the unshifted drag's does.
#[test]
fn shift_mid_drag_keeps_content_under_finger() {
    for curve in CURVES {
        let (mut shifted, mut plain) = (Rig::new(curve), Rig::new(curve));
        for r in [&mut shifted, &mut plain] {
            touch(&mut r.app, PointerPhase::Down, 600.0);
            touch(&mut r.app, PointerPhase::Move, 570.0);
            r.app.frame();
            touch(&mut r.app, PointerPhase::Move, 540.0);
            r.app.frame();
        }
        shifted.shift(250.0);
        for (step, at) in [(1, 500.0), (2, 450.0), (3, 400.0)] {
            for r in [&mut shifted, &mut plain] {
                touch(&mut r.app, PointerPhase::Move, at);
                r.app.frame();
            }
            let (s, p) = (shifted.offset(), plain.offset());
            assert!(
                close(s - 250.0, p, TOLERANCE_DP),
                "{curve:?} move {step}: {s} {p}"
            );
        }
        assert_eq!(shifted.heard(), [Dragging], "{curve:?}: still the drag");
        let host = (shifted.lift(curve, 400.0), plain.lift(curve, 400.0));
        for n in 1..=5 {
            shifted.release_frame(host.0, n);
            plain.release_frame(host.1, n);
            let (s, p) = (shifted.offset(), plain.offset());
            assert!(
                close(s - 250.0, p, TOLERANCE_DP),
                "{curve:?} release {n}: {s} {p}"
            );
        }
        assert_eq!(shifted.heard(), [Dragging, Flinging], "{curve:?}");
    }
}

impl Rig {
    /// The finger lifts at `at` dp; under `Host`, the id of the fling the host runs.
    fn lift(&mut self, curve: FlingCurve, at: f32) -> Option<FlingId> {
        touch(&mut self.app, PointerPhase::Up, at);
        (curve == FlingCurve::Host).then(|| the_host_fling(self.app.app_mut()))
    }
}

/// An animated scroll's target moves with a shift: the spring goes on towards it and lands on
/// the target plus the shift, frame by frame the unshifted animation's offset plus the shift.
#[test]
fn shift_moves_an_animated_target_too() {
    for curve in CURVES {
        let (mut shifted, mut plain) = (Rig::new(curve), Rig::new(curve));
        for r in [&mut shifted, &mut plain] {
            let handle = r.handle;
            r.app.update(|| handle.animate_to(2_000.0));
            r.app.frames(3);
        }
        shifted.shift(-120.0);
        loop {
            let more = (shifted.app.frame(), plain.app.frame());
            let (s, p) = (shifted.offset(), plain.offset());
            assert!(close(s + 120.0, p, TOLERANCE_DP), "{curve:?}: {s} {p}");
            assert_eq!(more.0, more.1, "{curve:?}: both move on, or neither");
            if !more.0 {
                break;
            }
        }
        assert_eq!(shifted.offset(), 1_880.0, "{curve:?}: on the moved target");
        assert_eq!(shifted.heard(), [Animating, Idle], "{curve:?}");
        shifted.app.assert_at_rest();
    }
}

/// A shift tells no phase, whatever moves the content: at rest, mid-drag, mid-fling, in a
/// bounce, and in an animated scroll.
#[test]
fn shift_reports_no_phase_change() {
    for curve in CURVES {
        let mut r = Rig::new(curve);
        r.shift(30.0);
        assert_eq!(r.heard(), [], "{curve:?}: at rest");
        touch(&mut r.app, PointerPhase::Down, 600.0);
        for at in [580.0, 560.0, 540.0, 520.0] {
            touch(&mut r.app, PointerPhase::Move, at);
            r.app.frame();
        }
        r.shift(30.0);
        assert_eq!(r.heard(), [Dragging], "{curve:?}: mid-drag");
        let host = r.lift(curve, 520.0);
        r.release_frame(host, 1);
        r.shift(30.0);
        r.release_frame(host, 2);
        assert_eq!(r.heard(), [Dragging, Flinging], "{curve:?}: mid-fling");
        let handle = r.handle;
        r.app.update(|| handle.animate_to(1_500.0));
        r.app.frame();
        r.shift(-30.0);
        r.app.frame();
        assert_eq!(r.heard()[2..], [Animating], "{curve:?}: mid-animation");
        r.app.settle();
        r.bounce_at_the_end(curve);
        let heard = r.heard().len();
        r.shift(-10.0);
        r.app.frame();
        assert_eq!(r.heard().len(), heard, "{curve:?}: mid-bounce");
        assert_eq!(r.heard().last(), Some(&Bouncing), "{curve:?}");
        r.app.settle();
        assert_eq!(r.heard().last(), Some(&Idle), "{curve:?}: the bounce ends");
    }
}

impl Rig {
    /// From rest, jumps near the end and flings into it, until the content bounces.
    fn bounce_at_the_end(&mut self, curve: FlingCurve) {
        let handle = self.handle;
        self.app.update(|| handle.jump_to(1e9));
        let end = self.offset();
        self.app.update(|| handle.jump_to(end - 100.0));
        let host = self.flick(curve);
        for n in 1..=100 {
            self.release_frame(host, n);
            if self.heard().last() == Some(&Bouncing) {
                return;
            }
        }
        panic!("{curve:?}: never bounced");
    }
}

/// Each motion of a scroll over 20,000 dp at 5,000 dp, its fling under `curve` (the host takes
/// it under `Host`, as in the foreground), with its name.
fn each_motion(curve: FlingCurve) -> Vec<(&'static str, Scroll)> {
    let config = FlingConfig::new(curve, 20.0, 8_000.0);
    let host = curve == FlingCurve::Host;
    let mut motions = Vec::new();
    motions.push(("idle", scroll_at(5_000.0, 20_000.0)));
    let mut s = scroll_at(5_000.0, 20_000.0);
    s.drag_start(0.0);
    s.drag_to(-40.0);
    motions.push(("drag", s));
    let mut s = scroll_at(5_000.0, 20_000.0);
    s.drag_start(0.0);
    s.release_with(-2_000.0, config, &mut |_| host);
    s.advance(FRAME_MS, None, &mut |_| false);
    motions.push(("fling", s));
    let mut s = scroll_at(19_200.0, 20_000.0);
    s.offset += 60.0;
    s.settle(0.0);
    motions.push(("bounce", s));
    let mut s = scroll_at(5_000.0, 20_000.0);
    s.animate_to(6_000.0);
    s.advance(FRAME_MS, None, &mut |_| false);
    motions.push(("animation", s));
    motions
}

/// A shift on the physics alone touches no heap, in every motion, under either curve.
/// Through a view's hook it costs [`HOOK_SHIFT_OPS`]: the two offset signals it writes.
#[test]
fn shift_touches_no_heap() {
    assert!(heap::is_installed(), "the counting allocator counts");
    for curve in CURVES {
        for (name, mut s) in each_motion(curve) {
            let before = s.offset;
            let (_, ops) = heap::count(|| s.shift(12.5));
            assert_eq!(ops, 0, "{curve:?} {name}");
            assert_eq!(s.offset, before + 12.5, "{curve:?} {name}: it shifted");
        }
        let mut r = Rig::new(curve);
        let host = r.flick(curve);
        r.release_frame(host, 1);
        let hook = r.hook.clone();
        let ops = r
            .app
            .update(move || heap::count(|| hook.correct(12.5, CONTENT_DP + 12.5, None)).1);
        assert_eq!(ops, HOOK_SHIFT_OPS, "{curve:?}: through the hook");
    }
}

/// Every motion on the physics goes on after a shift as if nothing moved: frame by frame the
/// shifted offset, less the shift, is the unshifted one's, and both rest on the same frame.
/// A spline and a decay fling, a glide fed reports, a bounce at the end, an animated scroll.
#[test]
fn every_motion_goes_on_after_a_shift() {
    for curve in [FlingCurve::Spline, FlingCurve::Decay, FlingCurve::Host] {
        let (shifted, plain) = (each_motion(curve), each_motion(curve));
        for ((name, mut s), (_, mut p)) in shifted.into_iter().zip(plain) {
            s.shift(-75.5);
            for n in 1..=1_000_u32 {
                let report = (curve == FlingCurve::Host && !n.is_multiple_of(3)).then(|| {
                    let (travelled, speed, state) = fake_report(GLIDE_DP_S, frames_ms(n));
                    FlingSample::new(travelled, speed, i64::from(n) * FRAME_NS, state)
                });
                let more = (
                    s.advance(FRAME_MS, report, &mut |_| false),
                    p.advance(FRAME_MS, report, &mut |_| false),
                );
                let at = format!("{curve:?} {name} frame {n}: {} {}", s.offset, p.offset);
                assert!(close(s.offset + 75.5, p.offset, TOLERANCE_DP), "{at}");
                assert_eq!(more.0, more.1, "{at}");
                if !more.0 {
                    break;
                }
            }
            assert!(!s.moves_by_itself(), "{curve:?} {name}: at rest");
        }
    }
}

/// A bounce at the start keeps its edge at 0, where the content starts: after a shift it
/// springs back to 0 and rests there.
#[test]
fn shifted_start_bounce_still_rests_at_zero() {
    let mut s = scroll_at(0.0, 20_000.0);
    s.offset = -60.0;
    s.settle(0.0);
    s.shift(20.0);
    assert_eq!(s.offset, -40.0);
    super::frames_until_rest(&mut s, None);
    assert_eq!(s.offset, 0.0);
}

/// A drag after a shift and then sizes that grew by the shift (rows above the anchor grew, as
/// a list sees it): the finger keeps its content, as the unshifted drag's.
#[test]
fn shift_then_new_sizes_keeps_the_drag() {
    let (mut s, mut p) = (scroll_at(5_000.0, 20_000.0), scroll_at(5_000.0, 20_000.0));
    for scroll in [&mut s, &mut p] {
        scroll.drag_start(0.0);
        scroll.drag_to(-40.0);
    }
    s.shift(300.0);
    assert!(!s.set_sizes(800.0, 20_300.0), "nothing stops");
    for at in [-80.0, -10.0, -150.0] {
        s.drag_to(at);
        p.drag_to(at);
        assert!(close(s.offset - 300.0, p.offset, TOLERANCE_DP), "{at}");
    }
}

/// A fling after a shift and then sizes that grew by the shift goes on as the unshifted one.
#[test]
fn shift_then_new_sizes_keeps_the_fling() {
    for curve in [FlingCurve::Spline, FlingCurve::Host] {
        let fling = |curve| each_motion(curve).into_iter().nth(2).expect("a fling").1;
        let (mut s, mut p) = (fling(curve), fling(curve));
        s.shift(300.0);
        assert!(!s.set_sizes(800.0, 20_300.0), "{curve:?}: nothing stops");
        for _ in 0..10 {
            s.advance(FRAME_MS, None, &mut |_| false);
            p.advance(FRAME_MS, None, &mut |_| false);
            assert!(close(s.offset - 300.0, p.offset, TOLERANCE_DP), "{curve:?}");
        }
        assert!(s.moves_by_itself(), "{curve:?}: still moving");
    }
}

/// A shift that is not finite is refused: nothing moves, in any motion.
#[test]
fn shift_refuses_a_delta_not_finite() {
    for curve in CURVES {
        for (name, mut s) in each_motion(curve) {
            let (offset, motion) = (s.offset, s.motion);
            for delta in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                s.shift(delta);
                let at = format!("{curve:?} {name} {delta}");
                assert_eq!((s.offset, s.motion), (offset, motion), "{at}");
            }
        }
    }
}

/// A shift at rest starts no frame ticker: the frame that shows it costs what the frame after a
/// jump to the same offset costs (a jump stops the ticker), and the view is at rest after it.
#[test]
fn shift_at_rest_starts_no_ticker() {
    for curve in CURVES {
        let (mut shifted, mut jumped) = (Rig::new(curve), Rig::new(curve));
        shifted.shift(50.0);
        let offset = jumped.offset;
        jumped.app.update(|| offset.set(50.0));
        let mut ops = Vec::new();
        for r in [&mut shifted, &mut jumped] {
            let app = &mut r.app;
            let (drawn, count) = heap::count(|| app.frame());
            assert!(drawn, "{curve:?}: the new offset is drawn");
            ops.push(count);
            assert_eq!(r.offset(), 50.0, "{curve:?}");
            r.app.assert_at_rest();
        }
        assert_eq!(ops[0], ops[1], "{curve:?}: shifted, then jumped");
        assert_eq!(shifted.heard(), [], "{curve:?}");
    }
}

/// A hook no view bound, and one whose view is gone, shift nothing and do not panic.
#[test]
fn hook_without_a_live_view_does_nothing() {
    let mut unbound = Rig::new(FlingCurve::Spline);
    let lone = ScrollHook::default();
    unbound
        .app
        .update(move || lone.correct(50.0, CONTENT_DP + 50.0, None));
    assert_eq!(
        unbound.offset(),
        0.0,
        "another view's hook moves nothing here"
    );
    let hook = ScrollHook::default();
    let slot: Slot<(Signal<bool>, Signal<f32>)> = Rc::default();
    let (keep, bound) = (slot.clone(), hook.clone());
    let mut app = TestApp::new(move || {
        let (shown, offset) = (signal(true), signal(0.0_f32));
        keep.set(Some((shown, offset)));
        move |cx: &mut BuildCx| {
            let holder = cx.element();
            let log = Log::default();
            let bound = bound.clone();
            cx.bind_children(holder, move |cx| -> Vec<ElementId> {
                if !shown.get() {
                    return Vec::new();
                }
                let rows: Vec<_> = (0..ROWS).map(|i| list_row(i, &log, false)).collect();
                let view = scroll_view(rows).offset(offset).scroll_hook(bound.clone());
                vec![view.build(cx)]
            });
            holder
        }
    });
    let (shown, offset) = slot.get().expect("built");
    let shift = |app: &mut TestApp, hook: &ScrollHook| {
        let hook = hook.clone();
        app.update(move || hook.correct(50.0, CONTENT_DP + 50.0, None));
    };
    shift(&mut app, &hook);
    assert_eq!(
        app.update(|| offset.get_untracked()),
        50.0,
        "bound: it shifts"
    );
    app.update(|| shown.set(false));
    app.settle();
    shift(&mut app, &hook);
    assert_eq!(
        app.update(|| offset.get_untracked()),
        50.0,
        "the view is gone"
    );
    app.assert_at_rest();
}

/// A row call's animated scroll goes on to where its row lies now, at its speed, and lands there:
/// never past it when the row came nearer, and from rest when the row is behind the content now.
#[test]
fn corrected_target_is_never_passed() {
    for (to, behind) in [
        (7_000.0, false),
        (5_600.0, false),
        (5_560.0, false),
        (5_100.0, true),
    ] {
        let mut s = scroll_at(5_000.0, 20_000.0);
        s.animate_to(6_000.0);
        s.bring_row();
        for _ in 0..3 {
            s.advance(FRAME_MS, None, &mut |_| false);
        }
        let from = s.offset;
        assert_eq!(from > to, behind, "to {to} from {from}");
        s.correct(0.0, 20_000.0, Some(to));
        assert_eq!(s.offset, from, "the content stays where it shows");
        let (low, high) = (from.min(to), from.max(to));
        while s.advance(FRAME_MS, None, &mut |_| false) {
            assert!((low..=high).contains(&s.offset), "to {to}: {}", s.offset);
        }
        assert_eq!(s.offset, to);
        assert_eq!(s.last_move(), LastMove::RowCall, "it rests on the row");
    }
}

/// A way to move the content, with its name.
type OtherScroll = (&'static str, fn(&mut Scroll));

/// What moves the content after a row call ends it: the list no longer keeps the row.
#[test]
fn any_other_scroll_ends_a_row_call() {
    let called = || {
        let mut s = scroll_at(5_000.0, 20_000.0);
        s.animate_to(6_000.0);
        s.bring_row();
        s
    };
    assert_eq!(called().last_move(), LastMove::RowCall);
    let others: [OtherScroll; 6] = [
        ("a touch", |s| {
            s.down();
        }),
        ("a drag", |s| s.drag_start(0.0)),
        ("a wheel step", |s| {
            s.wheel_step(-40.0);
        }),
        ("a jump", |s| {
            s.jump(100.0);
        }),
        ("an animation", |s| {
            s.animate_to(100.0);
        }),
        ("a page", |s| {
            s.page(framebind_core::ScrollStep::Forward);
        }),
    ];
    for (what, other) in others {
        let mut s = called();
        other(&mut s);
        let want = if what == "a page" {
            LastMove::Page
        } else {
            LastMove::Other
        };
        assert_eq!(s.last_move(), want, "{what}");
    }
}

/// A correction is followed by the layout's sizes, which change nothing more, in every motion:
/// the content in the range stays in it, also where the new length ends before it.
#[test]
fn sizes_after_a_correction_change_nothing() {
    for curve in CURVES {
        for (by, content) in [(300.0, 20_300.0), (300.0, 20_500.0), (-40.0, 4_900.0)] {
            for (name, mut s) in each_motion(curve) {
                let at = format!("{curve:?} {name} by {by} of {content}");
                s.correct(by, content, None);
                let (offset, motion) = (s.offset, s.motion);
                // An animation whose target is the end it was held to is there already.
                let landed = name == "animation" && by < 0.0;
                assert_eq!(s.set_sizes(800.0, content), landed, "{at}: what stops");
                assert_eq!(s.offset, offset, "{at}");
                assert!(landed || s.motion == motion, "{at}");
                assert!(name == "bounce" || s.in_range(offset), "{at}");
            }
        }
    }
}

/// A correction with a number that is not finite is refused whole.
#[test]
fn correction_refuses_numbers_not_finite() {
    for (name, mut s) in each_motion(FlingCurve::Spline) {
        let (offset, motion, max) = (s.offset, s.motion, s.max);
        for bad in [f32::NAN, f32::INFINITY] {
            s.correct(bad, 20_000.0, None);
            s.correct(1.0, bad, None);
            s.correct(1.0, 20_000.0, Some(bad));
            assert_eq!((s.offset, s.motion, s.max), (offset, motion, max), "{name}");
        }
    }
}
