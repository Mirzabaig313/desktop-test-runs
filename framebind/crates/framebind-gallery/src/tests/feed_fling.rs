//! The card feed under a slow swipe on the Poco (1268 by 2756 px, density 3.25, 120 Hz): the
//! release speed the scroll view takes from `adb shell input swipe 634 1653 634 1102 300`
//! (551 px in 300 ms, 1,837 px/s), what the in-tree spline does with it against Android's
//! `OverScroller` arithmetic, and how a host-run fling ends. The phone's own scroller is
//! modelled the way `framebind-widgets`' scroll tests model it: the speed decays by 2.15 a
//! second (probe of 2026-11-16).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    FlingConfig, FlingCurve, FlingId, FlingState, PlatformRequest, PointerEvent, PointerPhase,
    Signal,
};
use framebind_test::{TestApp, TestAppConfig};

use crate::scene_set::{Controls, SceneId, view};

const MS: i64 = 1_000_000;
/// The Poco's density.
const DENSITY: f32 = 3.25;
/// One frame at 120 Hz.
const FRAME_NS: i64 = 8_333_333;
/// The spacing of the events `input swipe` injects.
const EVENT_MS: i64 = 5;
/// The fake scroller's decay of speed, per second.
const DECAY: f32 = 2.15;
/// The swipe: 551 px up in 300 ms.
const SWIPE_PX: f32 = 551.0;
const SWIPE_MS: i64 = 300;
/// The true speed of the swipe in dp/s: 551 px over 0.3 s, over the density.
const SWIPE_DP_PER_S: f32 = SWIPE_PX / 0.3 / DENSITY;

/// The feed on the Poco, with its scroll offset, and the clock the test drives it by.
struct Feed {
    app: TestApp,
    offset: Signal<f32>,
    now_ns: i64,
}

impl Feed {
    fn new(curve: FlingCurve) -> Feed {
        let slot = Rc::new(Cell::new(None));
        let in_root = Rc::clone(&slot);
        let mut app = TestApp::from_config(
            TestAppConfig {
                width_px: 1268,
                height_px: 2756,
                scale: DENSITY,
                ..TestAppConfig::default()
            },
            move || {
                let controls = Controls::new();
                in_root.set(Some(controls.offset));
                view(SceneId::CardFeed, controls)
            },
        );
        // The platform's limits as the host converts them: 8,000 dp/s at most.
        let config = FlingConfig::new(curve, 50.0, 8_000.0);
        app.app_mut().set_fling_config(config);
        Feed {
            app,
            offset: slot.get().expect("the root was built"),
            now_ns: 200 * MS,
        }
    }

    fn offset_px(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked()) * DENSITY
    }

    fn touch(&mut self, phase: PointerPhase, y_px: f32) {
        let event = PointerEvent::touch(phase, 0, 634.0, y_px, self.now_ns);
        self.app.app_mut().pointer(event);
    }

    /// The swipe up the screen (the content moves towards the end): events every 5 ms and a
    /// frame every 8.33 ms; the requests the release made.
    fn swipe(&mut self) -> Vec<PlatformRequest> {
        self.swipe_towards(-1.0)
    }

    /// [`Feed::swipe`] in the direction `sign` along the screen's y axis: -1 up, 1 down (the
    /// content moves towards the start).
    fn swipe_towards(&mut self, sign: f32) -> Vec<PlatformRequest> {
        let top = 1653.0;
        self.touch(PointerPhase::Down, top);
        let moves = SWIPE_MS / EVENT_MS;
        let mut next_frame = self.now_ns + FRAME_NS;
        for i in 1..=moves {
            self.now_ns += EVENT_MS * MS;
            self.touch(
                PointerPhase::Move,
                top + sign * SWIPE_PX * i as f32 / moves as f32,
            );
            while next_frame <= self.now_ns {
                self.app.app_mut().frame(next_frame);
                next_frame += FRAME_NS;
            }
        }
        self.touch(PointerPhase::Up, top + sign * SWIPE_PX);
        self.app.app_mut().take_requests()
    }

    /// Writes the scroll offset, in dp.
    fn set_offset_dp(&mut self, dp: f32) {
        let offset = self.offset;
        self.app.update(|| offset.set(dp));
    }

    /// Draws frames until the app wants no more, reporting the fling `host` runs before each;
    /// returns the number of frames and how many of them moved the content by under half a
    /// pixel or not at all.
    fn run_out(&mut self, mut host: Option<FakeScroller>) -> RunOut {
        let mut out = RunOut::default();
        let mut shown = self.offset_px();
        while out.frames < 2_000 {
            self.now_ns += FRAME_NS;
            let finishing = host.is_some();
            if let Some(h) = host.take() {
                host = h.report(self.app.app_mut(), self.now_ns);
            }
            let wants = self
                .app
                .app_mut()
                .frame(self.now_ns)
                .is_some_and(|f| f.wants_next);
            out.frames += 1;
            if finishing && host.is_none() {
                out.finished_at = out.frames;
            }
            let at = self.offset_px();
            out.slow += u32::from((at - shown).abs() < 0.5);
            out.still += u32::from(at == shown);
            shown = at;
            if !wants {
                break;
            }
        }
        out.travelled_px = shown;
        out
    }
}

#[derive(Default)]
struct RunOut {
    frames: u32,
    /// The frame in which the host's `Finished` report came (0 until it does).
    finished_at: u32,
    slow: u32,
    still: u32,
    travelled_px: f32,
}

/// The phone's scroller as the scroll tests model it: from the start speed, the speed decays
/// by [`DECAY`] a second, and it finishes within 1 dp of its final distance.
struct FakeScroller {
    id: FlingId,
    speed: f32,
    start_ns: i64,
}

impl FakeScroller {
    fn of(requests: &[PlatformRequest], start_ns: i64) -> Option<FakeScroller> {
        requests.iter().find_map(|r| match r {
            PlatformRequest::FlingStart { id, speed, .. } => Some(FakeScroller {
                id: *id,
                speed: *speed,
                start_ns,
            }),
            _ => None,
        })
    }

    /// Reports this frame's state; the scroller itself while it runs on.
    fn report(self, app: &mut framebind_core::App, now_ns: i64) -> Option<FakeScroller> {
        let s = (now_ns - self.start_ns) as f32 / 1e9;
        let travelled = self.speed / DECAY * (1.0 - (-DECAY * s).exp());
        let speed = self.speed * (-DECAY * s).exp();
        if self.speed / DECAY - travelled <= 1.0 {
            app.report_fling(
                self.id,
                self.speed / DECAY,
                speed,
                FlingState::Finished,
                now_ns,
            );
            return None;
        }
        app.report_fling(self.id, travelled, speed, FlingState::Moving, now_ns);
        Some(self)
    }
}

/// The release speed the scroll view computes, in dp/s, is the swipe's true one, and the host
/// is asked for it in dp/s (the Android host turns that into px/s at the density).
#[test]
fn a_slow_swipe_asks_the_host_for_its_true_speed() {
    let mut feed = Feed::new(FlingCurve::Host);
    let requests = feed.swipe();
    let [PlatformRequest::FlingStart { speed, .. }] = requests[..] else {
        panic!("one fling start: {requests:?}");
    };
    assert!(
        (speed - SWIPE_DP_PER_S).abs() < SWIPE_DP_PER_S * 0.01,
        "{speed} dp/s against {SWIPE_DP_PER_S} dp/s"
    );
}

/// On the in-tree spline the same swipe flings as Android's `OverScroller` does at 1,837 px/s
/// at 520 dpi: about 235 px in about 0.37 s. The expected numbers are worked out here in px,
/// from `SplineOverScroller`'s formulas, apart from the spline's own dp arithmetic.
#[test]
fn the_spline_flings_a_slow_swipe_as_overscroller_does() {
    let ppi = 160.0_f64 * f64::from(DENSITY);
    let k = 0.015 * 9.806_65 * 39.37 * ppi * 0.84;
    let rate = 0.78_f64.ln() / 0.9_f64.ln();
    let l = (0.35 * f64::from(SWIPE_PX) / 0.3 / k).ln();
    let want_px = k * (rate / (rate - 1.0) * l).exp();
    let want_ms = 1_000.0 * (l / (rate - 1.0)).exp();
    assert!((want_px - 235.0).abs() < 1.0 && (want_ms - 365.0).abs() < 2.0);

    let mut feed = Feed::new(FlingCurve::Spline);
    assert!(
        feed.swipe().is_empty(),
        "the spline asks the host for nothing"
    );
    let released = feed.offset_px();
    let run = feed.run_out(None);
    let flung = f64::from(run.travelled_px - released);
    let frames_ms = f64::from(run.frames) * FRAME_NS as f64 / 1e6;
    assert!(
        (flung - want_px).abs() < 3.0,
        "{flung} px against {want_px} px"
    );
    assert!(
        (frames_ms - want_ms).abs() < 2.0 * FRAME_NS as f64 / 1e6,
        "{frames_ms} ms against {want_ms} ms"
    );
}

/// A fling the host runs follows the host's scroller to its `Finished` report and asks for no
/// frame after it; every frame until then moves the content (none is drawn for nothing). The
/// tail of frames that move it under half a pixel is the scroller's own: the view does not
/// cut it.
#[test]
fn a_host_fling_ends_with_the_hosts_finished_report() {
    let mut feed = Feed::new(FlingCurve::Host);
    let requests = feed.swipe();
    let released = feed.offset_px();
    let scroller = FakeScroller::of(&requests, feed.now_ns).expect("a fling start");
    let run = feed.run_out(Some(scroller));
    let flung = run.travelled_px - released;
    // The fake scroller's final distance is its start speed over the decay.
    let want = SWIPE_DP_PER_S / DECAY * DENSITY;
    assert!((flung - want).abs() < 2.0, "{flung} px against {want} px");
    assert_eq!(run.still, 0, "a frame with nothing moving was drawn");
    assert!(run.slow > 100, "the scroller's own slow tail: {}", run.slow);
    // The next frame wants nothing: the fling is over and the view is at rest.
    feed.now_ns += FRAME_NS;
    let next = feed.app.app_mut().frame(feed.now_ns);
    assert!(
        next.is_none_or(|f| !f.wants_next),
        "a frame is wanted at rest"
    );
}

/// A down swipe whose fling the host ends 0.37 px past the top (a fling that reaches the top
/// by a pixel fraction does) ends the view's frames in the frame of the `Finished` report. The
/// edge spring it hands over to rested by 0.01 dp, and drew 33 more frames at 120 Hz that each
/// moved the content by under half a pixel.
#[test]
fn a_fling_ending_past_the_top_stops_frames() {
    // The first pass finds where the swipe releases the content; the second starts so that
    // the scroller's final distance carries it 0.37 px past the top.
    let mut probe = Feed::new(FlingCurve::Host);
    probe.set_offset_dp(1_000.0);
    let requests = probe.swipe_towards(1.0);
    let released = probe.offset_px() / DENSITY;
    let scroller = FakeScroller::of(&requests, probe.now_ns).expect("a fling start");
    let distance = scroller.speed / DECAY;
    let start = 1_000.0 - released + distance - 0.37 / DENSITY;

    let mut feed = Feed::new(FlingCurve::Host);
    feed.set_offset_dp(start);
    let requests = feed.swipe_towards(1.0);
    let scroller = FakeScroller::of(&requests, feed.now_ns).expect("a fling start");
    let left = feed.offset_px() / DENSITY - distance;
    assert!(
        (left * DENSITY + 0.37).abs() < 0.05,
        "the fling ends {} px past the top",
        -left * DENSITY
    );
    let run = feed.run_out(Some(scroller));
    assert_eq!(
        run.frames, run.finished_at,
        "no frame after the Finished report"
    );
    assert_eq!(feed.offset_px(), 0.0, "at the top exactly");
}
