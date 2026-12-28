//! A frame in which a panic of the app's code was raised: another one is due at once, one time, whichever
//! step panicked, and an app that panics in every frame rests.

use super::*;
use framebind_core::{
    Dimension, LayoutStyle, Offsets, Position, Rgba, Visual, after, effect, ticker,
};
use framebind_render::backend::FAILED_FRAME_FOUND_BY;

/// The steps of a frame that run the app's code, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Timer,
    Ticker,
    FrameSignal,
    Canvas,
    Hover,
}

/// The step that panics, and how often the canvas was painted.
#[derive(Clone, Default)]
struct Page {
    panics: Rc<Cell<Option<Step>>>,
    paints: Rc<Cell<u32>>,
    top: Rc<Cell<Option<Signal<f32>>>>,
}

impl Page {
    fn at(&self, step: Step) {
        assert!(self.panics.get() != Some(step), "{step:?} fails");
    }

    /// A box at `top` dp that the page moves.
    fn config(&self) -> AppConfig {
        let app = self.clone();
        AppConfig::new(move || {
            let top = signal(0.0);
            app.top.set(Some(top));
            let app = app.clone();
            move |cx: &mut BuildCx| -> ElementId {
                let root = cx.element();
                let moved = cx.element();
                cx.bind_layout(moved, move || placed(top.get()));
                cx.bind_visual(moved, || Visual::default().background(Rgba(9, 9, 9, 255)));
                let (signals, paints, hovers) = (app.clone(), app.clone(), app.clone());
                let frame = cx.frame_signal(moved);
                effect(move || {
                    let _ = frame.get();
                    signals.at(Step::FrameSignal);
                });
                cx.on_hover_change(moved, move |_| hovers.at(Step::Hover));
                let canvas = cx.canvas(placed(300.0), move |_| {
                    let _ = top.get();
                    paints.paints.set(paints.paints.get() + 1);
                    paints.at(Step::Canvas);
                });
                cx.set_children(root, &[moved, canvas]);
                root
            }
        })
    }

    /// The host after its first frame, with the pointer over the box.
    fn host(&self) -> TestHost {
        let (mut host, _probe, _) = attached_with(self.config());
        assert!(!host.frame(0));
        host.core.app.hover(50.0, 20.0, 0);
        host.frame(1);
        assert_eq!(host.next_deadline_ns(), None, "at rest");
        host
    }

    /// Moves the box from under the pointer, so each step of the next frame has something to do.
    fn change(&self, host: &mut TestHost, top_dp: f32) {
        let top = self.top.get().expect("built");
        let (timer, ticks) = (self.clone(), self.clone());
        host.core.app.update(move || {
            top.set(top_dp);
            after(0, move || timer.at(Step::Timer));
            ticker(move |_| {
                ticks.at(Step::Ticker);
                false
            })
            .start();
        });
    }
}

fn placed(top: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(top),
            ..Offsets::default()
        },
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    }
}

/// Frame `n`, in which the app's code panics.
fn lose(host: &mut TestHost, n: i64, sync: &mut impl AccessibilitySync) {
    lose_at(host, n * FRAME_NS, sync);
}

/// The frame at `now_ns`, in which the app's code panics.
fn lose_at(host: &mut TestHost, now_ns: i64, sync: &mut impl AccessibilitySync) {
    let framed = catch_unwind(AssertUnwindSafe(|| host.core.frame(now_ns, sync)));
    assert!(framed.is_err(), "the panic goes on");
}

/// Waits until every frame handed over is counted as committed.
fn committed(host: &TestHost) {
    let since = std::time::Instant::now();
    while host.core.presented_frames() < host.submitted_frames() {
        assert!(since.elapsed() < WAIT, "the frame was presented");
        std::thread::yield_now();
    }
}

#[test]
fn a_frame_lost_at_any_step_is_drawn_again() {
    let mut failed = Vec::new();
    for step in [
        Step::Timer,
        Step::Ticker,
        Step::FrameSignal,
        Step::Canvas,
        Step::Hover,
    ] {
        let page = Page::default();
        let mut host = page.host();
        let before = host.submitted_frames();
        page.panics.set(Some(step));
        page.change(&mut host, 100.0);
        lose(&mut host, 1, &mut NoAccessibility);
        assert_eq!(host.submitted_frames(), before, "{step:?}: lost");
        let due = host.next_deadline_ns();
        page.panics.set(None);
        host.frame(2 * FRAME_NS);
        assert_eq!(host.submitted_frames(), before + 1, "{step:?}: drawn");
        let rests = host.next_deadline_ns().is_none();
        if due != Some(FRAME_NS) || !rests {
            failed.push((step, due, rests));
        }
    }
    assert!(failed.is_empty(), "due at once, then at rest: {failed:?}");
}

/// The app was told its frame was drawn, so only the host knows that it wanted the next one.
#[test]
fn a_panic_after_a_moving_frame_does_not_stop_the_movement() {
    let page = Page::default();
    let mut host = page.host();
    host.core.app.update(|| {
        ticker(|_| true).start();
    });
    assert!(host.frame(FRAME_NS));
    lose(&mut host, 2, &mut PanickingSync::default());
    assert_eq!(host.next_deadline_ns(), Some(2 * FRAME_NS));
    assert!(host.frame(3 * FRAME_NS), "it goes on");
    assert_eq!(host.next_deadline_ns(), None);
}

#[test]
fn an_app_that_panics_in_every_frame_rests() {
    let page = Page::default();
    let mut host = page.host();
    page.panics.set(Some(Step::Canvas));
    page.change(&mut host, 100.0);
    let paints = page.paints.get();
    let mut frames = 1;
    lose(&mut host, frames, &mut NoAccessibility);
    while host.next_deadline_ns().is_some() && frames < 10 {
        frames += 1;
        lose(&mut host, frames, &mut NoAccessibility);
    }
    assert_eq!(frames, 2, "one more try, no third");
    assert_eq!(page.paints.get() - paints, 2);
    page.panics.set(None);
    host.frame(3 * FRAME_NS);
    page.panics.set(Some(Step::Canvas));
    page.change(&mut host, 200.0);
    lose(&mut host, 4, &mut NoAccessibility);
    assert_eq!(
        host.next_deadline_ns(),
        Some(4 * FRAME_NS),
        "a new loss has its own try"
    );
}

/// A field whose config always panics, on a page that moves: the panic comes after each frame.
#[test]
fn a_movement_whose_every_frame_panics_rests() {
    let page = Page::default();
    let mut host = page.host();
    host.core.app.update(|| {
        ticker(|_| true).start();
    });
    lose(&mut host, 1, &mut PanickingSync::default());
    assert!(host.next_deadline_ns().is_some());
    lose(&mut host, 2, &mut PanickingSync::default());
    assert_eq!(host.next_deadline_ns(), None, "one more try, no third");
}

/// The first repaint after a return is handed over and then panics: it counts, so no repaint more is drawn.
#[test]
fn a_panic_after_a_repaint_of_the_return_does_not_draw_another() {
    let page = Page::default();
    let mut host = page.host();
    let before = host.submitted_frames();
    committed(&host);
    host.core.check_next_frames();
    lose(&mut host, 1, &mut PanickingSync::default());
    let mut n = 2;
    committed(&host);
    while host.frame(n * FRAME_NS) {
        committed(&host);
        n += 1;
        assert!(n < 20, "the check ends");
    }
    let drawn = host.submitted_frames() - before;
    assert_eq!(drawn, u64::from(FAILED_FRAME_FOUND_BY));
}

/// `page` on a new surface that gets its two extra frames (`new_surface.rs`), after its first frame.
fn on_a_new_surface(page: &Page) -> (TestHost, Probe) {
    let mut host = page.host();
    host.core.draw_again_on_new_surfaces();
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    host.frame(FRAME_NS);
    committed(&host);
    (host, probe)
}

#[test]
fn a_lost_extra_frame_of_a_new_surface_is_drawn_at_once() {
    let page = Page::default();
    let (mut host, _probe) = on_a_new_surface(&page);
    let before = host.submitted_frames();
    let due = host.next_deadline_ns().expect("the first extra frame");
    page.panics.set(Some(Step::Canvas));
    lose_at(&mut host, due, &mut NoAccessibility);
    assert_eq!(host.submitted_frames(), before, "lost");
    assert_eq!(host.next_deadline_ns(), Some(due));
    page.panics.set(None);
    host.frame(due);
    assert_eq!(host.submitted_frames(), before + 1, "drawn");
}

/// The first extra frame, its one more try, and the second extra frame: then the page rests.
#[test]
fn extra_frames_that_all_panic_end() {
    let page = Page::default();
    let (mut host, _probe) = on_a_new_surface(&page);
    page.panics.set(Some(Step::Canvas));
    let mut lost = 0;
    while let Some(at) = host.next_deadline_ns() {
        lose_at(&mut host, at, &mut NoAccessibility);
        lost += 1;
        assert!(lost < 10, "they end");
    }
    assert_eq!(lost, 3);
}
