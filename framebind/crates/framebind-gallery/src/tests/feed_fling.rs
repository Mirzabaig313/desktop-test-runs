//! A slow swipe on the card feed: the release speed, the spline against Android's `OverScroller`
//! formulas, and the end of a fling that the host runs.
//!
//! The swipe is that of `adb shell input swipe 634 1653 634 1102 300` at density 3.25 and 120 Hz.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    FlingConfig, FlingCurve, FlingId, FlingState, PlatformRequest, PointerEvent, PointerPhase,
    Signal,
};
use framebind_test::{TestApp, TestAppConfig};

use super::MS;
use crate::scene_set::{Controls, SceneId, view};

const DENSITY: f32 = 3.25;
const FRAME_NS: i64 = 8_333_333;
/// The spacing of the events that `input swipe` injects.
const EVENT_MS: i64 = 5;
/// The fake scroller's decay of speed, per second. Measured on a phone.
const DECAY: f32 = 2.15;
const SWIPE_PX: f32 = 551.0;
const SWIPE_MS: i64 = 300;
const SWIPE_DP_PER_S: f32 = SWIPE_PX / 0.3 / DENSITY;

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
        // The platform's limits as the host converts them, in dp/s.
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

    /// Swipes up with an event every 5 ms and a frame every 8.33 ms. Returns the requests that the
    /// release made.
    fn swipe(&mut self) -> Vec<PlatformRequest> {
        self.swipe_towards(-1.0)
    }

    /// [`Feed::swipe`] along the y axis, up for a `sign` of -1 and down for 1.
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

    fn set_offset_dp(&mut self, dp: f32) {
        let offset = self.offset;
        self.app.update(|| offset.set(dp));
    }

    /// Draws until no frame is wanted, reporting the fling that `host` runs before each.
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
    /// The frame in which the host reported `Finished`, or 0.
    finished_at: u32,
    slow: u32,
    still: u32,
    travelled_px: f32,
}

/// A model of the phone's scroller: its speed decays by [`DECAY`] a second, and it finishes within
/// 1 dp of its final distance.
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

    /// Reports this frame's state, and returns the scroller while it still runs.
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

/// In dp/s. The Android host converts it to px/s.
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

/// The expected values are worked out in px from the formulas of `SplineOverScroller`, apart from
/// the spline's own arithmetic in dp.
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

/// The last frames may move the content by less than half a pixel. That is the host's scroller, and
/// the view does not cut it.
#[test]
fn a_host_fling_ends_with_the_hosts_finished_report() {
    let mut feed = Feed::new(FlingCurve::Host);
    let requests = feed.swipe();
    let released = feed.offset_px();
    let scroller = FakeScroller::of(&requests, feed.now_ns).expect("a fling start");
    let run = feed.run_out(Some(scroller));
    let flung = run.travelled_px - released;
    // The scroller's final distance is its start speed over the decay.
    let want = SWIPE_DP_PER_S / DECAY * DENSITY;
    assert!((flung - want).abs() < 2.0, "{flung} px against {want} px");
    assert_eq!(run.still, 0, "a frame with nothing moving was drawn");
    assert!(run.slow > 100, "the scroller's own slow tail: {}", run.slow);
    feed.now_ns += FRAME_NS;
    let next = feed.app.app_mut().frame(feed.now_ns);
    assert!(
        next.is_none_or(|f| !f.wants_next),
        "a frame is wanted at rest"
    );
}

/// Handing a fraction of a pixel to the edge spring would draw about 33 more frames that nobody
/// sees.
#[test]
fn a_fling_ending_past_the_top_stops_frames() {
    // The first pass finds where the swipe lets go. The second starts so that the fling ends 0.37
    // px past the top.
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
