//! The extra frames of a new surface (`new_surface.rs`): the compositor may have lost the last of its first
//! ones, so the newest picture comes again, twice, and then the page rests.

use super::*;
use crate::host::return_check::RETURN_CHECK_MAX_NS;
use crate::testing::{Call, heap};
use framebind_core::{Rgba, Visual, wipe_sensitive};
use framebind_render::backend::RenderError;

const MS: i64 = 1_000_000;

/// The page's colours, told apart by the drawn clear colour.
fn page(step: u8) -> Rgba {
    Rgba(step, 200, 200, 255)
}

const AWAY: Rgba = Rgba(20, 20, 20, 255);

type Step = Rc<Cell<Option<Signal<u8>>>>;

struct NewSurfaceHost {
    host: TestHost,
    step: Signal<u8>,
    lines: Arc<Mutex<Vec<String>>>,
}

impl NewSurfaceHost {
    /// A host that `draws_again` or not, whose page is [`page`] of the step, or [`AWAY`] in the background,
    /// with no surface yet.
    fn new(draws_again: bool) -> NewSurfaceHost {
        let made: Step = Rc::default();
        let out = Rc::clone(&made);
        let config = AppConfig::new(move || {
            let step = signal(1_u8);
            out.set(Some(step));
            move |cx: &mut BuildCx| {
                let foreground = cx.env().foreground;
                let root = cx.element();
                cx.bind_visual(root, move || {
                    let shown = if foreground.get() {
                        page(step.get())
                    } else {
                        AWAY
                    };
                    Visual::default().background(shown)
                });
                root
            }
        });
        let (mut host, lines) = host_with(config);
        assert!(host.config(DENSITY, 1.0, 0, false));
        if draws_again {
            host.core.draw_again_on_new_surfaces();
        }
        let step = made.get().expect("built");
        NewSurfaceHost { host, step, lines }
    }

    fn show(&mut self, fake: FakeBackend) {
        self.host.attach(Box::new(fake), SIZE);
    }

    fn set(&mut self, step: u8) {
        let signal = self.step;
        self.host.core.app.update(|| signal.set(step));
    }

    /// A frame at `ms`, and the clear colour drawn when one was handed over, once it is committed.
    fn frame(&mut self, probe: &Probe, ms: i64) -> Option<Rgba> {
        let before = self.host.submitted_frames();
        self.host.frame(ms * MS);
        if self.host.submitted_frames() == before {
            return None;
        }
        let drawn = probe.drawn.recv_timeout(WAIT).expect("drawn");
        self.settle();
        Some(drawn.clear)
    }

    /// Waits until the frame drawn is counted as committed too, which comes just after it.
    fn settle(&self) {
        let started = Instant::now();
        while self.host.core.presented_frames() < self.host.submitted_frames() {
            assert!(started.elapsed() < WAIT, "the frame is committed");
            std::thread::yield_now();
        }
    }

    fn deadline_ms(&self) -> Option<i64> {
        self.host.next_deadline_ns().map(|at| at / MS)
    }
}

/// A shown host whose burst of three frames ended at 32 ms.
fn after_a_burst() -> (NewSurfaceHost, Probe) {
    let mut h = NewSurfaceHost::new(true);
    let (fake, probe) = FakeBackend::new();
    h.show(fake);
    burst(&mut h, &probe);
    (h, probe)
}

fn burst(h: &mut NewSurfaceHost, probe: &Probe) {
    for (step, ms) in [(1, 0), (2, 16), (3, 32)] {
        h.set(step);
        assert_eq!(h.frame(probe, ms), Some(page(step)));
    }
}

#[test]
fn the_newest_picture_comes_again_twice_then_rests() {
    let (mut h, probe) = after_a_burst();
    assert_eq!(h.deadline_ms(), Some(132), "the shell is told when");
    assert_eq!(h.frame(&probe, 131), None, "not before");
    assert_eq!(h.frame(&probe, 132), Some(page(3)));
    assert_eq!(h.deadline_ms(), Some(332), "300 ms after the burst");
    assert_eq!(h.frame(&probe, 331), None);
    assert_eq!(h.frame(&probe, 332), Some(page(3)));
    assert_eq!(h.deadline_ms(), None, "nothing is left to wake for");
    assert_eq!(h.frame(&probe, 10_000), None, "and the page rests");
}

#[test]
fn a_host_that_was_not_told_draws_once() {
    let mut h = NewSurfaceHost::new(false);
    let (fake, probe) = FakeBackend::new();
    h.show(fake);
    burst(&mut h, &probe);
    assert_eq!(h.deadline_ms(), None);
    assert_eq!(h.frame(&probe, 5_000), None);
}

#[test]
fn a_new_surface_with_no_frame_yet_wants_none() {
    let mut h = NewSurfaceHost::new(true);
    h.show(FakeBackend::new().0);
    assert_eq!(h.deadline_ms(), None);
}

#[test]
fn every_new_surface_gets_its_own() {
    let (mut h, first) = after_a_burst();
    assert_eq!(h.frame(&first, 132), Some(page(3)));
    let (fake, second) = FakeBackend::new();
    h.show(fake);
    assert_eq!(h.frame(&second, 1_000), Some(page(3)));
    assert_eq!(h.frame(&second, 1_100), Some(page(3)));
    assert_eq!(h.frame(&second, 1_300), Some(page(3)));
    assert_eq!(h.deadline_ms(), None);
}

/// A page that goes on changing does the work itself; the last frame it draws is followed all the same.
#[test]
fn a_changing_page_gets_no_extra_frame_until_it_rests() {
    let mut h = NewSurfaceHost::new(true);
    let (fake, probe) = FakeBackend::new();
    h.show(fake);
    for n in 0..100_u8 {
        h.set(n + 1);
        assert_eq!(h.frame(&probe, i64::from(n) * 16), Some(page(n + 1)));
    }
    assert_eq!(h.host.submitted_frames(), 100, "one for each change");
    let last = 99 * 16;
    assert_eq!(h.deadline_ms(), Some(last + 100));
    assert_eq!(h.frame(&probe, last + 100), Some(page(100)));
    assert_eq!(h.frame(&probe, last + 300), Some(page(100)));
    assert_eq!(h.deadline_ms(), None);
}

/// A step every 125 ms (a spinner in power saving) leaves room for the first extra frame, one time.
#[test]
fn a_slow_animation_gets_one_extra_frame_not_one_a_step() {
    let mut h = NewSurfaceHost::new(true);
    let (fake, probe) = FakeBackend::new();
    h.show(fake);
    let mut extra = 0;
    for n in 0..40_u8 {
        let at = i64::from(n) * 125;
        h.set(n + 1);
        assert_eq!(h.frame(&probe, at), Some(page(n + 1)));
        extra += u32::from(h.frame(&probe, at + 100).is_some());
    }
    assert_eq!(extra, 1);
}

/// A lock right after the first extra frame: the second comes 200 ms after the lock screen, with it.
#[test]
fn a_lock_in_between_is_the_picture_that_comes_again() {
    let (mut h, probe) = after_a_burst();
    assert_eq!(h.frame(&probe, 132), Some(page(3)));
    let step = h.step;
    h.host.core.app.update(|| {
        step.set(9);
        wipe_sensitive();
    });
    assert_eq!(h.frame(&probe, 140), Some(page(9)));
    assert_eq!(h.deadline_ms(), Some(340));
    assert_eq!(h.frame(&probe, 340), Some(page(9)), "never the page before");
    assert_eq!(h.deadline_ms(), None);
    h.host.detach();
    let calls = probe.calls.lock().expect("calls");
    let purges = calls
        .iter()
        .filter(|call| matches!(call, Call::Purge { .. }));
    assert_eq!(purges.count(), 1, "the lock's own");
}

/// The first frame of a cold start is committed late: the extra ones count from there.
#[test]
fn a_frame_not_committed_yet_is_waited_for() {
    let mut h = NewSurfaceHost::new(true);
    let (fake, probe) = FakeBackend::new();
    h.show(fake.gated());
    h.host.frame(0);
    probe.entered.recv_timeout(WAIT).expect("it draws");
    h.host.frame(100 * MS);
    assert_eq!(h.host.submitted_frames(), 1, "none close behind it");
    assert_eq!(h.deadline_ms(), Some(200));
    probe.go.send(()).expect("the draw waits");
    probe.drawn.recv_timeout(WAIT).expect("drawn");
    h.settle();
    assert_eq!(h.frame(&probe, 200), Some(page(1)));
    assert_eq!(h.frame(&probe, 400), Some(page(1)));
    assert_eq!(h.deadline_ms(), None);
}

/// With no drawable nothing is ever committed; the wakes end all the same.
#[test]
fn a_surface_that_shows_nothing_ends_the_wait() {
    let mut h = NewSurfaceHost::new(true);
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = u32::MAX;
    h.show(fake);
    h.host.frame(0);
    probe.drawn.recv_timeout(WAIT).expect("drawn");
    let mut wakes = 0;
    while let Some(at) = h.host.next_deadline_ns() {
        h.host.frame(at);
        wakes += 1;
        assert!(wakes < 1_000, "it ends");
    }
    assert_eq!(wakes, RETURN_CHECK_MAX_NS / (100 * MS));
    assert_eq!(h.host.submitted_frames(), 1);
}

#[test]
fn a_renderer_that_stopped_wakes_nobody() {
    let mut h = NewSurfaceHost::new(true);
    let (mut fake, probe) = FakeBackend::new();
    fake.results = vec![Err(RenderError::SurfaceLost)];
    h.show(fake);
    h.host.frame(0);
    probe.dropped.recv_timeout(WAIT).expect("it stops");
    assert_eq!(h.deadline_ms(), None);
    h.host.frame(200 * MS);
    assert_eq!(h.deadline_ms(), None);
}

/// In the background nothing is drawn and nothing wakes the app; the return's frame goes first.
#[test]
fn the_background_holds_the_extra_frames_back() {
    let (mut h, probe) = after_a_burst();
    h.host.foreground(false);
    let masked = probe.drawn.recv_timeout(WAIT).expect("the masked frame");
    assert_eq!(masked.clear, AWAY);
    assert_eq!(h.deadline_ms(), None);
    assert_eq!(h.frame(&probe, 132), None);
    h.host.foreground(true);
    assert_eq!(h.frame(&probe, 5_000), Some(page(3)));
    assert_eq!(h.frame(&probe, 5_200), Some(page(3)));
    assert_eq!(h.deadline_ms(), None);
}

#[test]
fn a_detach_ends_it() {
    let (mut h, _probe) = after_a_burst();
    h.host.detach();
    assert!(h.host.core.draw_again_ns().is_none());
}

/// A page that changes just when an extra frame is due draws one frame, which counts as that one.
#[test]
fn a_change_at_the_same_time_is_the_extra_frame() {
    let (mut h, probe) = after_a_burst();
    h.set(4);
    assert_eq!(h.frame(&probe, 132), Some(page(4)));
    assert_eq!(h.host.submitted_frames(), 4);
    assert_eq!(h.deadline_ms(), Some(332), "the second alone is left");
}

/// The extra frames draw what is there: no layout and no log line.
#[test]
fn the_extra_frames_lay_nothing_out_and_log_nothing() {
    let (mut h, probe) = after_a_burst();
    let layouts =
        |h: &NewSurfaceHost| framebind_core::testing::AppCounts::of(&h.host.core.app).layout_passes;
    let (before, logged) = (layouts(&h), lines(&h.lines).len());
    assert_eq!(h.frame(&probe, 132), Some(page(3)));
    assert_eq!(h.frame(&probe, 332), Some(page(3)));
    assert_eq!(layouts(&h), before);
    assert_eq!(lines(&h.lines).len(), logged);
}

/// What the rule adds to a frame at rest is a comparison.
#[test]
fn the_rule_uses_no_heap() {
    let (mut h, _probe) = after_a_burst();
    let used = heap::ops_here(|| {
        h.host.core.draw_again_when_due(40 * MS);
        h.host.core.note_new_surface(40 * MS, 0);
        assert!(h.host.core.draw_again_ns().is_some());
    });
    assert_eq!(used, 0);
}
