//! Host-run flings on the Rust side of the Android host (D-ANIM-06; plan task 5): the two
//! requests in px, the platform's limits in dp, the per-frame reports, their checks and their
//! cost on the heap.

use super::*;
use crate::host::fling::{MAX_SAMPLE_FLOATS, fling_sample_floats};
use crate::test_support::heap;
use framebind_core::{
    Env, FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample, FlingState, HostFling,
    host_fling,
};
use framebind_host::host::event_time::{MAX_RELEASE_AFTER_FRAME_NS, MAX_RELEASE_BEFORE_FRAME_NS};
use std::time::Duration;

/// The test phone's density and its platform's fling limits (`ViewConfiguration`, read by the
/// scroller probe of 2026-11-16).
const PHONE_DENSITY: f32 = 3.25;
const MIN_FLING_PX: i32 = 163;
const MAX_FLING_PX: i32 = 26_000;
/// A frame time after the start, ns.
const T: i64 = 50 * FRAME_NS;

/// A host on an app whose root holds two host-fling handles, and the app's `Env`.
struct Rig {
    host: Host,
    env: Env,
    flings: [HostFling; 2],
}

/// What the rig's root view hands out when it is built.
type Built = (Env, [HostFling; 2]);

fn rig(density: f32) -> Rig {
    rig_on(density, gallery())
}

/// A [`rig`] whose host was built from `config`: the app's own choices, such as its fling curve.
fn rig_on(density: f32, config: AppConfig) -> Rig {
    let (mut host, _) = host_with(config);
    assert!(host.config(density, 1.0, 0, false));
    let made: Rc<Cell<Option<Built>>> = Rc::default();
    let m = Rc::clone(&made);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, move || {
        move |cx: &mut BuildCx| {
            m.set(Some((cx.env(), [host_fling(), host_fling()])));
            framebind_widgets::spacer().build(cx)
        }
    });
    let (env, flings) = made.get().expect("built");
    Rig { host, env, flings }
}

impl Rig {
    /// Starts handle `i`'s fling at `speed` dp/s, vertically, and takes its start request.
    fn start(&mut self, i: usize, speed: f32) -> FlingId {
        let fling = self.flings[i];
        assert!(
            self.host
                .core
                .app
                .update(|| fling.start(speed, FlingAxis::Vertical))
        );
        let request = self.host.take_request().expect("a start request");
        assert_eq!(request.kind, ime::REQUEST_FLING_START);
        let id = request.numbers()[ime::SLOT_FLING_ID];
        FlingId::new(u32::try_from(id).expect("an id")).expect("an id")
    }

    fn sample(&mut self, i: usize) -> Option<FlingSample> {
        let fling = self.flings[i];
        self.host.core.app.update(|| fling.sample())
    }

    fn config(&mut self) -> FlingConfig {
        let env = self.env;
        self.host.core.app.update(|| env.fling.get_untracked())
    }
}

/// An id as Kotlin carries it, in the samples' float array.
fn float(id: FlingId) -> f32 {
    id.get() as f32
}

#[test]
fn fling_requests_encode_in_px() {
    let id = FlingId::new(9).expect("an id");
    let start = |axis| PlatformRequest::FlingStart {
        id,
        speed: 4_240.0,
        axis,
    };
    let encoded = |r| {
        let r = ime::encode(r, PHONE_DENSITY);
        (r.kind, r.args, r.text.clone())
    };
    assert_eq!(
        encoded(start(FlingAxis::Vertical)),
        (
            ime::REQUEST_FLING_START,
            [9, 13_780, ime::FLING_AXIS_VERTICAL, 0],
            None
        )
    );
    assert_eq!(
        encoded(start(FlingAxis::Horizontal)),
        (
            ime::REQUEST_FLING_START,
            [9, 13_780, ime::FLING_AXIS_HORIZONTAL, 0],
            None
        )
    );
    assert_eq!(
        encoded(PlatformRequest::FlingStop { id }),
        (ime::REQUEST_FLING_STOP, [9, 0, 0, 0], None)
    );
    // The speed is a whole px/s from 1 to `i32::MAX`.
    for (speed, px) in [(0.01, 1), (1e12, i64::from(i32::MAX)), (f32::NAN, 1)] {
        let r = PlatformRequest::FlingStart {
            id,
            speed,
            axis: FlingAxis::Vertical,
        };
        let numbers = ime::encode(r, PHONE_DENSITY).numbers();
        assert_eq!(numbers[ime::SLOT_FLING_SPEED_PX], px, "{speed} dp/s");
    }
    fling_requests_keep_their_place_among_the_keyboards();
}

/// Through the host, the fling requests come in order with the keyboard's.
fn fling_requests_keep_their_place_among_the_keyboards() {
    let (mut host, _probe, _) = focused_field(false);
    assert!(host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    let fling = host.core.app.update(host_fling);
    assert!(
        host.core
            .app
            .update(|| fling.start(4_240.0, FlingAxis::Horizontal))
    );
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("hi")), 1, 0));
    host.core.app.update(|| fling.stop());
    let drained = drain(&mut host);
    let id = drained
        .iter()
        .find(|r| r.kind == ime::REQUEST_FLING_START)
        .map(|r| r.numbers()[ime::SLOT_FLING_ID])
        .expect("a start");
    // 4,240 dp/s at the tests' density of 2.75.
    assert_eq!(
        drained,
        [
            request_of(ime::REQUEST_START_INPUT, [0, 0, -1, -1], None),
            request_of(
                ime::REQUEST_FLING_START,
                [id, 11_660, ime::FLING_AXIS_HORIZONTAL, 0],
                None
            ),
            request_of(ime::REQUEST_SELECTION_CHANGED, [2, 2, -1, -1], None),
            request_of(ime::REQUEST_FLING_STOP, [id, 0, 0, 0], None),
        ]
    );
}

#[test]
fn fling_config_reaches_the_app_in_dp() {
    let mut r = rig(PHONE_DENSITY);
    assert_eq!(r.config(), FlingConfig::default(), "the spline until told");
    assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    let c = r.config();
    assert_eq!(c.curve, FlingCurve::Host);
    assert!((c.min_speed - 50.15).abs() < 0.01, "{}", c.min_speed);
    assert!((c.max_speed - 8_000.0).abs() < 0.01, "{}", c.max_speed);
    assert!(
        !r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX),
        "the same again wants no frame"
    );
    assert!(r.host.fling_config(false, MIN_FLING_PX, MAX_FLING_PX));
    assert_eq!(r.config().curve, FlingCurve::Spline);
    assert!((r.config().min_speed - 50.15).abs() < 0.01);
    // Limits that are not positive, or out of order, keep the defaults' (the curve stays).
    let default = FlingConfig::default();
    for (min, max) in [
        (0, MAX_FLING_PX),
        (MIN_FLING_PX, -5),
        (MAX_FLING_PX, MIN_FLING_PX),
    ] {
        r.host.fling_config(true, min, max);
        let c = r.config();
        assert_eq!(c.curve, FlingCurve::Host);
        assert_eq!(
            (c.min_speed, c.max_speed),
            (default.min_speed, default.max_speed)
        );
    }
}

#[test]
fn an_app_spline_choice_keeps_the_spline_config() {
    let mut r = rig_on(
        PHONE_DENSITY,
        gallery().with_fling_curve(FlingCurve::Spline),
    );
    // The phone's scroller is enabled, and the app's choice still wins; the limits are the
    // platform's.
    assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    let c = r.config();
    assert_eq!(c.curve, FlingCurve::Spline);
    assert!((c.min_speed - 50.15).abs() < 0.01, "{}", c.min_speed);
    assert!((c.max_speed - 8_000.0).abs() < 0.01, "{}", c.max_speed);
    // A scroller the phone does not offer gives the spline too.
    assert!(r.host.fling_config(false, MIN_FLING_PX, MAX_FLING_PX));
    assert_eq!(r.config().curve, FlingCurve::Spline);
    // A density change converts the limits again and keeps the choice.
    assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    assert!(r.host.config(2.0, 1.0, 0, false));
    let c = r.config();
    assert_eq!(c.curve, FlingCurve::Spline);
    assert!((c.min_speed - 81.5).abs() < 0.01, "{}", c.min_speed);
}

#[test]
fn no_choice_or_a_host_choice_keeps_the_host_config() {
    let configs = [gallery(), gallery().with_fling_curve(FlingCurve::Host)];
    for config in configs {
        let mut r = rig_on(PHONE_DENSITY, config);
        assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
        let c = r.config();
        assert_eq!(c.curve, FlingCurve::Host);
        assert!((c.min_speed - 50.15).abs() < 0.01, "{}", c.min_speed);
        // A phone with no scroller to offer still falls back to the spline.
        assert!(r.host.fling_config(false, MIN_FLING_PX, MAX_FLING_PX));
        assert_eq!(r.config().curve, FlingCurve::Spline);
    }
}

#[test]
fn fling_samples_reach_the_app_in_dp() {
    let mut r = rig(PHONE_DENSITY);
    r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX);
    let a = r.start(0, 4_240.0);
    let b = r.start(1, 1_000.0);
    assert_eq!(r.sample(0), None, "no report yet");
    r.host.fling_samples(
        T,
        &[float(a), 325.0, 6_500.0, 0.0, float(b), 650.0, 0.0, 1.0],
    );
    assert_eq!(
        r.sample(0),
        Some(FlingSample::new(100.0, 2_000.0, T, FlingState::Moving))
    );
    assert_eq!(
        r.sample(1),
        Some(FlingSample::new(200.0, 0.0, T, FlingState::Finished))
    );
    r.host
        .fling_samples(T + FRAME_NS, &[float(a), 975.0, 0.0, 2.0]);
    assert_eq!(
        r.sample(0),
        Some(FlingSample::new(
            300.0,
            0.0,
            T + FRAME_NS,
            FlingState::Dropped
        ))
    );
    // The time follows the event-time rule: a report a little before the last frame is for
    // that frame, and one with no time (0) too.
    let c = r.start(0, 4_240.0);
    r.host.frame(2 * T);
    r.host
        .fling_samples(2 * T - 1_000, &[float(c), 325.0, 6_500.0, 0.0]);
    assert_eq!(r.sample(0).map(|s| s.time_ns), Some(2 * T));
    r.host.fling_samples(0, &[float(c), 650.0, 6_500.0, 0.0]);
    assert_eq!(r.sample(0).map(|s| s.time_ns), Some(2 * T));
}

#[test]
fn bad_fling_samples_are_ignored() {
    let mut r = rig(PHONE_DENSITY);
    r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX);
    let id = float(r.start(0, 4_240.0));
    let (inf, nan) = (f32::INFINITY, f32::NAN);
    for bad in [
        [nan, 325.0, 6_500.0, 0.0],
        [inf, 325.0, 6_500.0, 0.0],
        [-id, 325.0, 6_500.0, 0.0],
        [id + 0.5, 325.0, 6_500.0, 0.0],
        [16_777_216.0, 325.0, 6_500.0, 0.0],
        [id, nan, 6_500.0, 0.0],
        [id, inf, 6_500.0, 0.0],
        [id, -1.0, 6_500.0, 0.0],
        [id, 325.0, nan, 0.0],
        [id, 325.0, inf, 0.0],
        [id, 325.0, -1.0, 0.0],
        [id, 325.0, 6_500.0, 3.0],
        [id, 325.0, 6_500.0, 0.5],
        [id, 325.0, 6_500.0, -1.0],
        [id, 325.0, 6_500.0, nan],
    ] {
        r.host.fling_samples(T, &bad);
        assert_eq!(r.sample(0), None, "{bad:?} is ignored");
    }
    // A bad entry leaves the good one beside it, and a part entry at the end is not read.
    r.host
        .fling_samples(T, &[nan, 0.0, 0.0, 0.0, id, 325.0, 6_500.0, 0.0, id, 650.0]);
    assert_eq!(
        r.sample(0),
        Some(FlingSample::new(100.0, 2_000.0, T, FlingState::Moving))
    );
    // The floats read from Kotlin's array: whole entries, at most the array's and eight.
    for (len, count, floats) in [
        (32, 2, 8),
        (32, 8, 32),
        (8, 5, 8),
        (7, 2, 4),
        (64, 16, MAX_SAMPLE_FLOATS),
        (32, 0, 0),
        (32, -1, 0),
        (32, i32::MIN, 0),
        (0, 8, 0),
    ] {
        assert_eq!(fling_sample_floats(len, count), floats, "{len}, {count}");
    }
}

#[test]
fn the_density_changing_drops_host_flings() {
    let mut r = rig(PHONE_DENSITY);
    r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX);
    let a = r.start(0, 4_240.0);
    r.host.fling_samples(T, &[float(a), 325.0, 6_500.0, 0.0]);
    assert!(r.host.config(2.0, 1.0, 0, false));
    assert_eq!(r.sample(0).map(|s| s.state), Some(FlingState::Dropped));
    assert_eq!(
        drain(&mut r.host),
        [request_of(
            ime::REQUEST_FLING_STOP,
            [i64::from(a.get()), 0, 0, 0],
            None
        )]
    );
    // The platform's limits again, at the new density.
    let c = r.config();
    assert_eq!(c.curve, FlingCurve::Host);
    assert!((c.min_speed - 81.5).abs() < 0.01, "{}", c.min_speed);
    assert!((c.max_speed - 13_000.0).abs() < 0.01, "{}", c.max_speed);
    // A late report for it changes nothing.
    r.host
        .fling_samples(T + FRAME_NS, &[float(a), 650.0, 0.0, 1.0]);
    assert_eq!(r.sample(0).map(|s| s.state), Some(FlingState::Dropped));

    // A host that never sent limits keeps the spline across a density change.
    let mut plain = rig(PHONE_DENSITY);
    assert!(plain.host.config(2.0, 1.0, 0, false));
    assert_eq!(plain.config(), FlingConfig::default());
}

#[test]
fn going_to_the_background_drops_host_flings() {
    let mut r = rig(PHONE_DENSITY);
    r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX);
    let a = r.start(0, 4_240.0);
    r.host.fling_samples(T, &[float(a), 325.0, 6_500.0, 0.0]);
    r.host.foreground(false);
    assert_eq!(r.sample(0).map(|s| s.state), Some(FlingState::Dropped));
    assert_eq!(
        drain(&mut r.host),
        [request_of(
            ime::REQUEST_FLING_STOP,
            [i64::from(a.get()), 0, 0, 0],
            None
        )]
    );
}

#[test]
fn fling_samples_touch_no_heap() {
    let mut r = rig(PHONE_DENSITY);
    r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX);
    let a = float(r.start(0, 4_240.0));
    let b = float(r.start(1, 1_000.0));
    let samples = [
        f32::NAN,
        0.0,
        0.0,
        0.0,
        a,
        325.0,
        6_500.0,
        0.0,
        b,
        650.0,
        0.0,
        1.0,
    ];
    let ops = heap::ops_here(|| r.host.fling_samples(T, &samples));
    assert_eq!(ops, 0, "heap operations in fling_samples");
    // It did its work.
    assert_eq!(r.sample(0).map(|s| s.travelled), Some(100.0));
    assert_eq!(r.sample(1).map(|s| s.state), Some(FlingState::Finished));
}

/// Frames of a gallery page's fling measured after the release.
const FLING_FRAMES: i64 = 24;

/// A fake platform scroller in px: distance and speed `t` s after a start at `v` px/s (an
/// exponential decay at 2.15 per second, as the scroll view's tests use).
fn fake_scroller(v: f32, t: f32) -> (f32, f32) {
    let decay = (-2.15 * t).exp();
    (v / 2.15 * (1.0 - decay), v * decay)
}

/// Waits until the fake renderer has been quiet for a while, so no frame of before is still
/// on its way.
fn drain_drawn(probe: &Probe) {
    while probe.drawn.recv_timeout(Duration::from_millis(200)).is_ok() {}
}

/// A host that has flicked a list of the gallery and released it.
struct Flicked {
    host: Host,
    probe: Probe,
    log_lines: Arc<Mutex<Vec<String>>>,
    /// The last frame number the drag used.
    n: i64,
    /// The release's event time, ns.
    up_ns: i64,
    /// The fling start the release asked of the platform, if it asked for one.
    start: Option<ime::Request>,
}

/// A host on `config` that flicks the gallery's List page after a slow drag (which fills the
/// statistics window and lets the renderer hand scenes back). The phone offers its scroller
/// (`fling_config`) when `platform_scroller` is set.
fn flick_list(config: AppConfig, platform_scroller: bool) -> Flicked {
    flick_page(config, platform_scroller, &[LIST_PAGE])
}

/// The steps from the Home screen to the List page: the label of the row to tap.
const LIST_PAGE: &str = "List";
/// The steps to the Mixed heights screen: a row of Home, then a row of the Lists page.
const MIXED_PAGE: [&str; 2] = ["Lists", "Mixed heights"];

/// [`flick_list`] on the screen at the end of `path`, the label of the row to tap on each screen
/// from Home on; each is settled before the next tap.
fn flick_page(config: AppConfig, platform_scroller: bool, path: &[&str]) -> Flicked {
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    if platform_scroller {
        assert!(host.fling_config(true, 138, 22_000));
    }
    draw(&mut host, &probe, 0);
    start_a11y(&mut host);
    let mut n = 1;
    for label in path {
        let tree = host.core.app.accessibility_tree();
        assert!(act(&mut host, Action::Click, node_labelled(&tree, label)));
        while host.frame(n * FRAME_NS) {
            n += 1;
            assert!(n < 600 * path.len() as i64, "{label} never settled");
        }
    }
    host.a11y_deactivate();
    drain_drawn(&probe);
    drop(drain(&mut host));
    let (x, mut y) = (540.0, 1_800.0);
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        x,
        y,
        n * FRAME_NS,
    ));
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    for step in 0..warm_up + 4 {
        n += 1;
        // The first move passes the touch slop, so every frame after it scrolls.
        y -= match step {
            0 => 60.0,
            s if s < warm_up => 2.0,
            _ => 60.0,
        };
        host.touch(PointerSample::new(
            ACTION_MOVE,
            0,
            TOOL_TYPE_FINGER,
            x,
            y,
            n * FRAME_NS,
        ));
        draw(&mut host, &probe, n);
    }
    let up_ns = (n + 1) * FRAME_NS - FRAME_NS / 2;
    host.touch(PointerSample::new(
        ACTION_UP,
        0,
        TOOL_TYPE_FINGER,
        x,
        y,
        up_ns,
    ));
    let start = drain(&mut host)
        .into_iter()
        .find(|r| r.kind == ime::REQUEST_FLING_START);
    Flicked {
        host,
        probe,
        log_lines,
        n,
        up_ns,
        start,
    }
}

/// The UI thread's heap operations in each of [`FLING_FRAMES`] frames of a flick on the
/// gallery's List page (or the screen at the end of `path`), after the release, on the spline or (`host_curve`) on a fake platform
/// scroller that reports before each frame as Kotlin does. `None` for a frame in which the
/// host wrote its statistics line.
fn list_fling_heap(host_curve: bool) -> Vec<Option<u64>> {
    page_fling_heap(host_curve, &[LIST_PAGE])
}

/// [`list_fling_heap`] for the screen at the end of `path`.
fn page_fling_heap(host_curve: bool, path: &[&str]) -> Vec<Option<u64>> {
    let Flicked {
        mut host,
        probe,
        log_lines,
        n,
        up_ns,
        start,
    } = flick_page(gallery(), host_curve, path);
    assert_eq!(start.is_some(), host_curve, "a host fling starts");
    let logged = || log_lines.lock().expect("log lock").len();
    (1..=FLING_FRAMES)
        .map(|k| {
            let now = (n + k) * FRAME_NS;
            let mut report = [0.0; 4];
            if let Some(start) = &start {
                let numbers = start.numbers();
                let speed_px = numbers[ime::SLOT_FLING_SPEED_PX] as f32;
                let (travelled, speed) = fake_scroller(speed_px, (now - up_ns) as f32 / 1e9);
                report = [numbers[ime::SLOT_FLING_ID] as f32, travelled, speed, 0.0];
            }
            let before = logged();
            let (ui, _) = heap::measure(|| {
                if host_curve {
                    host.fling_samples(now, &report);
                }
                assert!(host.frame(now), "the fling goes on");
            });
            probe.drawn.recv_timeout(WAIT).expect("frame drawn");
            drop(drain(&mut host));
            (logged() == before).then_some(ui)
        })
        .collect()
}

/// A release on a scroll view starts a platform fling under the default curve, and none when the
/// app chose the spline, though the phone offers its scroller in both.
#[test]
fn a_spline_choice_sends_no_fling_start_on_a_release() {
    let default = flick_list(gallery(), true);
    assert!(
        default.start.is_some(),
        "the platform's scroller by default"
    );
    let host_choice = flick_list(gallery().with_fling_curve(FlingCurve::Host), true);
    assert!(
        host_choice.start.is_some(),
        "the host choice is the default"
    );
    let spline = flick_list(gallery().with_fling_curve(FlingCurve::Spline), true);
    assert_eq!(spline.start, None, "the app's spline runs in the core");
}

/// A frame of a host-run fling costs the UI thread no more heap operations than a frame of
/// the spline's (spec §8.1): the reports go into fixed slots. Both move the list and write its
/// offset, which allocates, and a row coming into view builds; so the fewest operations of a
/// mid-fling frame are compared, the frame that only moves the list.
#[test]
fn a_host_fling_frame_costs_no_more_heap_than_a_spline_fling_frame() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let spline = list_fling_heap(false);
    let host = list_fling_heap(true);
    let (spline_min, host_min) = (fewest_fling_ops(&spline), fewest_fling_ops(&host));
    assert!(spline_min.is_some() && host_min.is_some());
    assert!(
        host_min <= spline_min,
        "UI heap operations per frame: host {host:?}, spline {spline:?}"
    );
}

/// The fewest operations of a mid-fling frame: the frame that only moves the list.
fn fewest_fling_ops(frames: &[Option<u64>]) -> Option<u64> {
    frames[4..].iter().flatten().min().copied()
}

/// A mid-fling frame of the Mixed heights screen (a measured, keyed list) costs no more heap
/// operations than the same frame of the List page's fixed list, under the spline and under the
/// host's curve: measuring adds nothing to a frame that builds no row.
#[test]
fn mixed_list_fling_frame_costs_a_fixed_ones() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    for host_curve in [false, true] {
        let fixed = list_fling_heap(host_curve);
        let mixed = page_fling_heap(host_curve, &MIXED_PAGE);
        let (fixed_min, mixed_min) = (fewest_fling_ops(&fixed), fewest_fling_ops(&mixed));
        assert!(fixed_min.is_some() && mixed_min.is_some());
        assert!(
            mixed_min <= fixed_min,
            "UI heap operations per frame (host curve {host_curve}): mixed {mixed:?}, list {fixed:?}"
        );
    }
}

/// A fling start taken right after a finger's `Up` carries that `Up`'s event time as its fourth
/// number, so Kotlin starts the platform's fling from it (spec §4.3); a start taken after a
/// frame (the bounce's throw-back) carries 0, and so does one before any frame.
#[test]
fn a_fling_start_after_an_up_carries_the_up_time() {
    let mut r = rig(PHONE_DENSITY);
    assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    r.host.frame(T);
    let up = T + 5_000_000;
    r.host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        0,
        10.0,
        10.0,
        T + 1_000_000,
    ));
    r.host
        .touch(PointerSample::new(ACTION_UP, 0, 0, 10.0, 10.0, up));
    let fling = r.flings[0];
    assert!(
        r.host
            .core
            .app
            .update(|| fling.start(900.0, FlingAxis::Vertical))
    );
    let request = r.host.take_request().expect("a start request");
    assert_eq!(
        request.numbers()[ime::SLOT_FLING_UP_NS],
        up,
        "the Up's time"
    );
    r.host.frame(T + FRAME_NS);
    let fling = r.flings[1];
    assert!(
        r.host
            .core
            .app
            .update(|| fling.start(900.0, FlingAxis::Vertical))
    );
    let request = r.host.take_request().expect("a start request");
    assert_eq!(
        request.numbers()[ime::SLOT_FLING_UP_NS],
        0,
        "after a frame: no release time"
    );

    let mut fresh = rig(PHONE_DENSITY);
    assert!(fresh.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    fresh
        .host
        .touch(PointerSample::new(ACTION_UP, 0, 0, 10.0, 10.0, up));
    let fling = fresh.flings[0];
    assert!(
        fresh
            .host
            .core
            .app
            .update(|| fling.start(900.0, FlingAxis::Vertical))
    );
    let request = fresh.host.take_request().expect("a start request");
    assert_eq!(
        request.numbers()[ime::SLOT_FLING_UP_NS],
        0,
        "before any frame: no release time"
    );
}

/// One `Up` starts one fling from its time: the first fling start request after it takes the
/// time, and a second one before the next `Up` carries 0.
#[test]
fn only_the_first_fling_start_after_an_up_carries_its_time() {
    let mut r = rig(PHONE_DENSITY);
    assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
    r.host.frame(T);
    let up = T + 5_000_000;
    r.host
        .touch(PointerSample::new(ACTION_UP, 0, 0, 10.0, 10.0, up));
    let (first, second) = (r.flings[0], r.flings[1]);
    assert!(
        r.host
            .core
            .app
            .update(|| first.start(900.0, FlingAxis::Vertical))
    );
    let request = r.host.take_request().expect("a start request");
    assert_eq!(
        request.numbers()[ime::SLOT_FLING_UP_NS],
        up,
        "the first takes the Up's time"
    );
    assert!(
        r.host
            .core
            .app
            .update(|| second.start(900.0, FlingAxis::Vertical))
    );
    let request = r.host.take_request().expect("a start request");
    assert_eq!(
        request.numbers()[ime::SLOT_FLING_UP_NS],
        0,
        "the second carries 0"
    );
}

/// The `Up`'s time comes from Kotlin, so it is checked against the last frame's time before
/// it is handed back: one too far before that frame, or too far after it, is not used (0).
#[test]
fn an_up_time_out_of_bounds_is_not_used() {
    let frame = 100 * FRAME_NS;
    let cases = [
        (
            frame - MAX_RELEASE_BEFORE_FRAME_NS,
            frame - MAX_RELEASE_BEFORE_FRAME_NS,
        ),
        (frame - MAX_RELEASE_BEFORE_FRAME_NS - 1, 0),
        (
            frame + MAX_RELEASE_AFTER_FRAME_NS,
            frame + MAX_RELEASE_AFTER_FRAME_NS,
        ),
        (frame + MAX_RELEASE_AFTER_FRAME_NS + 1, 0),
    ];
    for (up, want) in cases {
        let mut r = rig(PHONE_DENSITY);
        assert!(r.host.fling_config(true, MIN_FLING_PX, MAX_FLING_PX));
        r.host.frame(frame);
        r.host
            .touch(PointerSample::new(ACTION_UP, 0, 0, 10.0, 10.0, up));
        let fling = r.flings[0];
        assert!(
            r.host
                .core
                .app
                .update(|| fling.start(900.0, FlingAxis::Vertical))
        );
        let request = r.host.take_request().expect("a start request");
        assert_eq!(
            request.numbers()[ime::SLOT_FLING_UP_NS],
            want,
            "Up at {up}, frame at {frame}"
        );
    }
}
