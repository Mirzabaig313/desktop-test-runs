//! The host-set fling config (its default, how the app writes it, bad limits), and host-run
//! flings: the handle, the requests, the reports, the watchdog and every way a fling stops.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_text::{Font, TextPainter};

use super::{
    FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample, FlingState, HostFling,
    MAX_HOST_FLINGS, host_fling,
};
use crate::{
    App, BuildCx, Dimension, Env, LayoutStyle, PlatformRequest, PointerEvent, PointerPhase, Scope,
    Ticker, create_scope, ticker,
};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An app with an empty root, after its first frame, and its env.
fn app_and_env() -> (App, Env) {
    let made = Rc::new(Cell::new(None::<Env>));
    let m = Rc::clone(&made);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            m.set(Some(cx.env()));
            cx.element()
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame");
    let env = made.get().expect("set while building");
    (app, env)
}

fn fling_of(app: &mut App, env: Env) -> FlingConfig {
    app.update(|| env.fling.get_untracked())
}

#[test]
fn the_default_is_todays_spline() {
    let want = FlingConfig::new(FlingCurve::Spline, 20.0, 8_000.0);
    assert_eq!(FlingConfig::default(), want);
    let (mut app, env) = app_and_env();
    assert_eq!(
        fling_of(&mut app, env),
        want,
        "the env starts at the default"
    );
}

#[test]
fn set_fling_config_writes_only_a_change() {
    let (mut app, env) = app_and_env();
    let runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(FlingConfig::default()));
    let (r, s) = (runs.clone(), seen.clone());
    app.update(move || {
        crate::effect(move || {
            s.set(env.fling.get());
            r.set(r.get() + 1);
        });
    });
    assert_eq!(runs.get(), 1);

    app.set_fling_config(FlingConfig::default());
    assert_eq!(runs.get(), 1, "the default on a fresh app writes nothing");

    let host = FlingConfig::new(FlingCurve::Host, 50.0, 8_000.0);
    app.set_fling_config(host);
    assert_eq!((runs.get(), seen.get()), (2, host));
    app.set_fling_config(host);
    assert_eq!(runs.get(), 2, "the same value writes nothing");
    assert!(app.frame(0).is_none(), "and asks for no frame");

    // A bad config repeated is the same sanitised value: one write, not one per call.
    let bad = FlingConfig::new(FlingCurve::Spline, f32::NAN, 8_000.0);
    app.set_fling_config(bad);
    assert_eq!((runs.get(), seen.get()), (3, FlingConfig::default()));
    app.set_fling_config(bad);
    assert_eq!(runs.get(), 3, "a repeated bad config writes nothing");
}

#[test]
fn bad_limits_fall_back() {
    let (mut app, env) = app_and_env();
    let host_default = FlingConfig::new(FlingCurve::Host, 20.0, 8_000.0);
    let bad = [
        (f32::NAN, 8_000.0),
        (50.0, f32::NAN),
        (-50.0, 8_000.0),
        (50.0, -8_000.0),
        (0.0, 8_000.0),
        (50.0, 0.0),
        (f32::INFINITY, 8_000.0),
        (50.0, f32::INFINITY),
        (f32::NEG_INFINITY, 8_000.0),
        (50.0, f32::NEG_INFINITY),
        (9_000.0, 8_000.0),
    ];
    for (min, max) in bad {
        // A good config between each, so every bad one is a change.
        let good = FlingConfig::new(FlingCurve::Spline, 30.0, 6_000.0);
        app.set_fling_config(good);
        assert_eq!(fling_of(&mut app, env), good);
        app.set_fling_config(FlingConfig::new(FlingCurve::Host, min, max));
        assert_eq!(
            fling_of(&mut app, env),
            host_default,
            "min {min}, max {max}: the default limits, the curve kept"
        );
    }

    // In order and positive is kept as given, equal limits included.
    let equal = FlingConfig::new(FlingCurve::Host, 400.0, 400.0);
    app.set_fling_config(equal);
    assert_eq!(fling_of(&mut app, env), equal);
}

#[test]
fn new_keeps_the_values_as_given() {
    let raw = FlingConfig::new(FlingCurve::Host, f32::NAN, -1.0);
    assert!(raw.min_speed.is_nan(), "not checked by `new`");
    assert_eq!((raw.curve, raw.max_speed), (FlingCurve::Host, -1.0));
    // `checked` is what makes them usable.
    assert_eq!(
        raw.checked(),
        FlingConfig::new(FlingCurve::Host, 20.0, 8_000.0)
    );
}

// Host-run flings.

const MS: i64 = 1_000_000;
/// A 120 Hz frame, rounded. Nothing here relies on frames being evenly spaced.
const FRAME: i64 = 8 * MS;
const HOST: FlingConfig = FlingConfig::new(FlingCurve::Host, 20.0, 8_000.0);

/// What each follower's ticker saw at its last call.
type Seen = Rc<RefCell<Vec<Option<FlingSample>>>>;
/// What the rig's root view made: the env, the handles and their followers.
type Made = Rc<RefCell<Option<(Env, Vec<HostFling>, Vec<Ticker>)>>>;

/// An app whose root view made `n` host-fling handles, each with a ticker that follows it as a
/// scroll view does: it reads the sample every frame and goes on while the fling runs. The
/// tickers start stopped; [`Rig::start`] starts a fling and its ticker. The first frame, at 0,
/// is drawn; the host curve is set.
struct Rig {
    app: App,
    env: Env,
    flings: Vec<HostFling>,
    tickers: Vec<Ticker>,
    seen: Seen,
    /// The time of the last frame drawn or attempted.
    now: i64,
}

impl Rig {
    fn new(n: usize) -> Rig {
        let made: Made = Rc::default();
        let seen: Seen = Rc::new(RefCell::new(vec![None; n]));
        let (m, s) = (made.clone(), seen.clone());
        let mut app = App::new(painter(), move || {
            let mut flings = Vec::new();
            let mut tickers = Vec::new();
            for i in 0..n {
                let f = host_fling();
                let s = s.clone();
                tickers.push(ticker(move |_| {
                    s.borrow_mut()[i] = f.sample();
                    f.is_running()
                }));
                flings.push(f);
            }
            move |cx: &mut BuildCx| {
                *m.borrow_mut() = Some((cx.env(), flings, tickers));
                cx.element()
            }
        });
        app.set_viewport(100, 100, 1.0);
        assert!(app.frame(0).is_some(), "the first frame");
        app.set_fling_config(HOST);
        let (env, flings, tickers) = made.borrow_mut().take().expect("built");
        Rig {
            app,
            env,
            flings,
            tickers,
            seen,
            now: 0,
        }
    }

    /// Starts fling `i` (outside a frame or event) and its follower; returns what `start` said.
    fn start(&mut self, i: usize, speed: f32) -> bool {
        let (f, t) = (self.flings[i], self.tickers[i]);
        self.app.update(|| {
            let started = f.start(speed, FlingAxis::Vertical);
            if started {
                t.start();
            }
            started
        })
    }

    /// The id of fling `i`'s running fling, from the start request just queued.
    fn started_id(&mut self) -> FlingId {
        match self.fling_requests().as_slice() {
            [PlatformRequest::FlingStart { id, .. }] => *id,
            other => panic!("one start queued, not {other:?}"),
        }
    }

    /// Starts fling `i` at 1,000 dp/s and returns its id.
    fn run(&mut self, i: usize) -> FlingId {
        assert!(self.start(i, 1_000.0), "fling {i} starts");
        self.started_id()
    }

    fn fling_requests(&mut self) -> Vec<PlatformRequest> {
        self.app
            .take_requests()
            .into_iter()
            .filter(|r| {
                matches!(
                    r,
                    PlatformRequest::FlingStart { .. } | PlatformRequest::FlingStop { .. }
                )
            })
            .collect()
    }

    /// The next frame, 8 ms on; whether it wants another.
    fn frame(&mut self) -> bool {
        self.now += FRAME;
        self.app.frame(self.now).is_some_and(|f| f.wants_next)
    }

    fn report(&mut self, id: FlingId, travelled: f32, speed: f32, state: FlingState) {
        let at = self.now + FRAME;
        self.app.report_fling(id, travelled, speed, state, at);
    }

    fn sample(&mut self, i: usize) -> Option<FlingSample> {
        let f = self.flings[i];
        self.app.update(|| f.sample())
    }

    fn is_running(&mut self, i: usize) -> bool {
        let f = self.flings[i];
        self.app.update(|| f.is_running())
    }

    fn stop(&mut self, i: usize) {
        let f = self.flings[i];
        self.app.update(|| f.stop());
    }

    fn seen(&self, i: usize) -> Option<FlingSample> {
        self.seen.borrow()[i]
    }
}

fn stop_of(id: FlingId) -> PlatformRequest {
    PlatformRequest::FlingStop { id }
}

fn moving(travelled: f32, speed: f32, time_ns: i64) -> FlingSample {
    FlingSample::new(travelled, speed, time_ns, FlingState::Moving)
}

#[test]
fn host_fling_needs_the_host_curve() {
    let mut rig = Rig::new(2);
    rig.app.set_fling_config(FlingConfig::default());
    assert!(
        !rig.start(0, 1_000.0),
        "the spline: the caller runs its own curve"
    );
    assert!(!rig.is_running(0));
    assert_eq!(rig.fling_requests(), [], "nothing for the host");

    rig.app.set_fling_config(HOST);
    for bad in [0.0, -1_000.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!rig.start(0, bad), "speed {bad}");
        assert_eq!(rig.fling_requests(), [], "speed {bad}: nothing queued");
    }

    let (a, b) = (rig.flings[0], rig.flings[1]);
    assert!(rig.app.update(|| a.start(4_240.0, FlingAxis::Vertical)));
    assert!(rig.app.update(|| b.start(300.0, FlingAxis::Horizontal)));
    assert!(rig.is_running(0) && rig.is_running(1));
    assert_eq!(rig.sample(0), None, "no report yet");
    let requests = rig.fling_requests();
    let [
        PlatformRequest::FlingStart {
            id: ia,
            speed: 4_240.0,
            axis: FlingAxis::Vertical,
        },
        PlatformRequest::FlingStart {
            id: ib,
            speed: 300.0,
            axis: FlingAxis::Horizontal,
        },
    ] = requests.as_slice()
    else {
        panic!("two starts with their speeds and axes, not {requests:?}");
    };
    assert_ne!(ia, ib);
    assert_eq!(
        format!("{:?}", requests[1]),
        format!("FlingStart {{ id: {ib:?}, speed: 300.0, axis: Horizontal }}")
    );
    assert_eq!(
        format!("{:?}", stop_of(*ia)),
        format!("FlingStop {{ id: {ia:?} }}")
    );
    assert!(ia.get() < 1 << 24 && ib.get() < 1 << 24, "exact in an f32");

    // A start under another curve still stops the fling the handle ran: the caller is about
    // to run its own curve, and two motions must not run at once. (An app may write the
    // signal directly.)
    let env = rig.env;
    rig.app.update(|| env.fling.set(FlingConfig::default()));
    assert!(!rig.app.update(|| a.start(1_000.0, FlingAxis::Vertical)));
    assert_eq!(rig.fling_requests(), [stop_of(*ia)]);
    assert!(!rig.is_running(0) && rig.is_running(1));
}

#[test]
fn fling_ids_are_checked_numbers() {
    assert_eq!(FlingId::new(0).map(FlingId::get), Some(0));
    assert_eq!(
        FlingId::new((1 << 24) - 1).map(FlingId::get),
        Some((1 << 24) - 1)
    );
    assert_eq!(FlingId::new(1 << 24), None, "not exact in an f32");
    assert_eq!(FlingId::new(u32::MAX), None);
}

#[test]
fn reports_reach_the_running_fling_only() {
    let mut rig = Rig::new(2);
    let ia = rig.run(0);
    let ib = rig.run(1);
    let t = rig.now + FRAME;

    rig.report(ia, 10.0, 900.0, FlingState::Moving);
    assert_eq!(rig.sample(0), Some(moving(10.0, 900.0, t)));
    assert_eq!(rig.sample(1), None, "only its own fling's");

    // `travelled` never goes back; the speed and time are the report's.
    rig.app
        .report_fling(ia, 5.0, 800.0, FlingState::Moving, t + 1);
    assert_eq!(rig.sample(0), Some(moving(10.0, 800.0, t + 1)));
    // Values that are not finite are no report; a negative speed is 0.
    rig.app
        .report_fling(ia, f32::NAN, 700.0, FlingState::Moving, t + 2);
    rig.app
        .report_fling(ia, 12.0, f32::INFINITY, FlingState::Moving, t + 2);
    assert_eq!(rig.sample(0), Some(moving(10.0, 800.0, t + 1)));
    rig.app
        .report_fling(ia, 12.0, -3.0, FlingState::Moving, t + 3);
    assert_eq!(rig.sample(0), Some(moving(12.0, 0.0, t + 3)));
    // Nor does its time.
    rig.app
        .report_fling(ia, 13.0, 2.0, FlingState::Moving, t + 1);
    assert_eq!(
        rig.sample(0),
        Some(moving(13.0, 2.0, t + 3)),
        "the time kept"
    );

    // Ids no fling holds: never issued (generation 0), or out of range.
    rig.app
        .report_fling(FlingId::new(0).unwrap(), 50.0, 1.0, FlingState::Moving, t);
    rig.app
        .report_fling(FlingId::new(7).unwrap(), 50.0, 1.0, FlingState::Moving, t);
    assert_eq!(rig.sample(0), Some(moving(13.0, 2.0, t + 3)));
    assert_eq!(rig.sample(1), None);

    // A stopped fling's reports are ignored, also once its slot is reused.
    rig.stop(0);
    assert_eq!(rig.fling_requests(), [stop_of(ia)]);
    rig.report(ia, 20.0, 500.0, FlingState::Moving);
    assert_eq!(rig.sample(0), None, "stopped");
    let ia2 = rig.run(0);
    assert_ne!(ia2, ia, "a new generation");
    rig.report(ia, 30.0, 400.0, FlingState::Moving);
    assert_eq!(rig.sample(0), None, "the old generation's report");
    rig.report(ia2, 1.0, 999.0, FlingState::Moving);
    assert_eq!(rig.sample(0), Some(moving(1.0, 999.0, rig.now + FRAME)));
    assert_eq!(rig.sample(1), None);
    rig.report(ib, 2.0, 998.0, FlingState::Moving);
    assert_eq!(rig.sample(1), Some(moving(2.0, 998.0, rig.now + FRAME)));
}

#[test]
fn generations_wrap_below_the_id_limit() {
    let mut rig = Rig::new(1);
    rig.run(0);
    rig.stop(0);
    rig.fling_requests();
    // 2^21 generations of a slot fit below 2^24: start slot 0 three before the last one, and
    // run past the wrap.
    rig.app
        .update(|| super::host_flings().set_generation(0, super::host::GENERATIONS - 3));
    let mut last = rig.run(0);
    let near_limit = last;
    assert_eq!(near_limit.get() >> 3, super::host::GENERATIONS - 3);
    for _ in 0..6 {
        rig.stop(0);
        assert_eq!(rig.fling_requests(), [stop_of(last)]);
        let id = rig.run(0);
        assert!(id.get() < 1 << 24);
        assert_ne!(id, last, "each start a new id");
        assert_ne!(id.get() >> 3, 0, "generation 0 is never issued");
        last = id;
    }
    assert!(last.get() < near_limit.get(), "it wrapped");
    rig.report(last, 3.0, 9.0, FlingState::Moving);
    assert_eq!(rig.sample(0).map(|s| s.travelled), Some(3.0));
}

#[test]
fn stop_queues_a_stop_once() {
    let mut rig = Rig::new(1);
    rig.stop(0);
    assert_eq!(rig.fling_requests(), [], "nothing ran");
    let id = rig.run(0);
    rig.report(id, 4.0, 900.0, FlingState::Moving);
    rig.stop(0);
    rig.stop(0);
    assert_eq!(rig.fling_requests(), [stop_of(id)], "one stop");
    assert!(!rig.is_running(0));
    assert_eq!(rig.sample(0), None, "a stop forgets the reports");
    let f = rig.flings[0];
    assert_eq!(rig.app.update(|| f.start_time_ns()), None);

    // A fling the host finished or dropped needs no stop.
    for state in [FlingState::Finished, FlingState::Dropped] {
        let id = rig.run(0);
        rig.report(id, 4.0, 0.0, state);
        assert!(!rig.is_running(0), "{state:?} ends it");
        rig.stop(0);
        assert_eq!(
            rig.fling_requests(),
            [],
            "{state:?}: the host stopped already"
        );
    }
}

#[test]
fn the_scope_going_stops_its_fling() {
    let made: Rc<Cell<Option<(Scope, HostFling)>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let scope = create_scope(None);
        let f = scope.run(host_fling);
        m.set(Some((scope, f)));
        |cx: &mut BuildCx| cx.element()
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0);
    app.set_fling_config(HOST);
    let (scope, f) = made.get().expect("built");
    assert!(app.update(|| f.start(1_000.0, FlingAxis::Vertical)));
    let requests = app.take_requests();
    let [PlatformRequest::FlingStart { id, .. }] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    app.update(|| scope.dispose());
    assert_eq!(app.take_requests(), [stop_of(*id)]);
    app.report_fling(*id, 1.0, 1.0, FlingState::Moving, 1);
    assert!(!app.update(|| f.is_running()), "dead");
    assert_eq!(app.update(|| f.sample()), None);
    assert!(
        !app.update(|| f.start(1_000.0, FlingAxis::Vertical)),
        "a dead handle starts nothing"
    );
    assert_eq!(app.take_requests(), []);

    // Its slot is free: eight others can run.
    let mut rig = Rig::new(MAX_HOST_FLINGS + 1);
    rig.run(0);
    let flings = rig.flings.clone();
    let scope = rig.app.update(|| {
        let scope = create_scope(None);
        scope.run(|| {
            let g = host_fling();
            assert!(g.start(1_000.0, FlingAxis::Vertical));
        });
        scope
    });
    rig.fling_requests();
    rig.app.update(|| scope.dispose());
    assert_eq!(rig.fling_requests().len(), 1, "its stop");
    for (i, f) in flings.iter().enumerate().skip(1).take(MAX_HOST_FLINGS - 1) {
        assert!(
            rig.app.update(|| f.start(1_000.0, FlingAxis::Vertical)),
            "fling {i}"
        );
    }
}

#[test]
fn a_ninth_fling_falls_back() {
    let mut rig = Rig::new(MAX_HOST_FLINGS + 1);
    for i in 0..MAX_HOST_FLINGS {
        assert!(rig.start(i, 1_000.0), "fling {i}");
    }
    assert_eq!(rig.fling_requests().len(), MAX_HOST_FLINGS);
    assert!(!rig.start(MAX_HOST_FLINGS, 1_000.0), "every slot is busy");
    assert_eq!(rig.fling_requests(), [], "nothing queued for it");
    assert!(!rig.is_running(MAX_HOST_FLINGS));
    rig.stop(3);
    rig.fling_requests();
    assert!(rig.start(MAX_HOST_FLINGS, 1_000.0), "a slot came free");
}

#[test]
fn a_silent_host_drops_the_fling_after_three_frames() {
    let mut rig = Rig::new(1);
    let id = rig.run(0);
    let started = rig.now;
    // A host that reports keeps it running, a first report of 0 included.
    for n in 0..10 {
        rig.report(id, n as f32 * 8.0, 1_000.0, FlingState::Moving);
        assert!(rig.frame(), "frame {n}");
    }
    // Two silent frames, then a report: the count starts again.
    assert!(rig.frame());
    assert!(rig.frame());
    rig.report(id, 100.0, 900.0, FlingState::Moving);
    assert!(rig.frame());
    assert!(rig.frame());
    assert!(rig.frame());
    assert!(rig.is_running(0), "two silent frames since the last report");
    assert_eq!(rig.fling_requests(), []);

    // The third silent frame drops it: the follower sees `Dropped` in that frame and stops.
    rig.frame();
    assert!(!rig.is_running(0));
    assert_eq!(rig.fling_requests(), [stop_of(id)]);
    let dropped = FlingSample::new(100.0, 900.0, rig.now, FlingState::Dropped);
    assert_eq!(
        rig.seen(0),
        Some(dropped),
        "where it last was, at this frame"
    );
    assert_eq!(rig.sample(0), Some(dropped));
    assert!(rig.app.frame(rig.now + FRAME).is_none(), "no frame after");
    assert_eq!(rig.app.next_deadline_ns(), None, "no deadline");

    // A late report for it changes nothing and queues nothing.
    rig.report(id, 200.0, 800.0, FlingState::Moving);
    assert_eq!(rig.sample(0), Some(dropped));
    assert_eq!(rig.fling_requests(), []);

    // A host that never answers: dropped after three frames, at its start values.
    let id = rig.run(0);
    assert!(rig.frame() && rig.frame());
    rig.frame();
    assert_eq!(rig.fling_requests(), [stop_of(id)]);
    assert_eq!(
        rig.seen(0),
        Some(FlingSample::new(0.0, 1_000.0, rig.now, FlingState::Dropped))
    );
    assert!(rig.app.frame(rig.now + FRAME).is_none());
    assert!(started < rig.now);
}

#[test]
fn a_fling_without_frames_is_not_counted() {
    // The table asks for no frame: with nothing following the fling, no frame comes, so no
    // frame counts a missed report. (A scroll view always follows its fling with a ticker.)
    let mut rig = Rig::new(1);
    let f = rig.flings[0];
    assert!(rig.app.update(|| f.start(1_000.0, FlingAxis::Vertical)));
    assert!(rig.app.frame(rig.now + FRAME).is_none(), "no frame wanted");
    assert_eq!(rig.app.next_deadline_ns(), None);
    assert!(rig.is_running(0));
}

#[test]
fn the_background_drops_host_flings() {
    let mut rig = Rig::new(3);
    let ia = rig.run(0);
    let ib = rig.run(1);
    rig.report(ia, 40.0, 700.0, FlingState::Moving);
    rig.frame();
    rig.app.set_foreground(false);
    let mut stops = rig.fling_requests();
    stops.sort_by_key(|r| match r {
        PlatformRequest::FlingStop { id } => id.get(),
        _ => u32::MAX,
    });
    let mut want = [stop_of(ia), stop_of(ib)];
    want.sort_by_key(|r| match r {
        PlatformRequest::FlingStop { id } => id.get(),
        _ => u32::MAX,
    });
    assert_eq!(stops, want);
    assert!(!rig.is_running(0) && !rig.is_running(1));
    let s = rig.sample(0).expect("the drop is its last sample");
    assert_eq!((s.state, s.travelled), (FlingState::Dropped, 40.0));
    assert_eq!(s.time_ns, rig.now, "timed at the last frame");
    assert_eq!(rig.sample(2), None, "never ran");
    rig.app.set_foreground(true);
    assert_eq!(rig.fling_requests(), [], "nothing on return");
    // The followers see the drop at their next call and stop.
    rig.frame();
    assert_eq!(rig.seen(1).map(|s| s.state), Some(FlingState::Dropped));
    assert!(rig.app.frame(rig.now + FRAME).is_none());
}

#[test]
fn drop_host_flings_stops_every_one() {
    let mut rig = Rig::new(4);
    let ids: Vec<FlingId> = (0..3).map(|i| rig.run(i)).collect();
    let done = rig.run(3);
    rig.report(done, 90.0, 0.0, FlingState::Finished);
    rig.app.drop_host_flings();
    let stops = rig.fling_requests();
    assert_eq!(stops.len(), 3, "{stops:?}");
    for id in ids {
        assert!(stops.contains(&stop_of(id)));
    }
    for i in 0..3 {
        assert!(!rig.is_running(i));
        assert_eq!(rig.sample(i).map(|s| s.state), Some(FlingState::Dropped));
    }
    assert_eq!(
        rig.sample(3).map(|s| s.state),
        Some(FlingState::Finished),
        "an ended fling keeps its final report"
    );
    rig.app.drop_host_flings();
    assert_eq!(rig.fling_requests(), [], "nothing left to stop");
}

#[test]
fn a_finished_report_is_seen_before_the_slot_is_freed() {
    let mut rig = Rig::new(MAX_HOST_FLINGS + 1);
    let id = rig.run(0);
    rig.report(id, 300.0, 600.0, FlingState::Moving);
    assert!(rig.frame());
    rig.report(id, 450.0, 51.0, FlingState::Finished);
    let at = rig.now + FRAME;
    rig.frame();
    let last = FlingSample::new(450.0, 51.0, at, FlingState::Finished);
    assert_eq!(
        rig.seen(0),
        Some(last),
        "the follower read the final report"
    );
    assert!(!rig.is_running(0));
    assert!(rig.app.frame(rig.now + FRAME).is_none(), "no frame after");
    assert_eq!(rig.app.next_deadline_ns(), None);
    assert_eq!(rig.fling_requests(), [], "the host ended it: no stop");

    // A report after the end (the host repeating its final position) changes nothing.
    rig.report(id, 450.0, 51.0, FlingState::Moving);
    assert_eq!(
        rig.sample(0),
        Some(last),
        "kept until the handle starts or stops"
    );

    // The slot itself is free at once: an idle view that finished does not hold it, so eight
    // others run while it still reads its final report.
    for i in 1..=MAX_HOST_FLINGS {
        assert!(rig.start(i, 1_000.0), "fling {i}");
    }
    assert_eq!(rig.sample(0), Some(last));
    rig.stop(0);
    assert_eq!(rig.sample(0), None);
}

#[test]
fn the_start_counts_from_the_event() {
    let mut rig = Rig::new(1);
    let f = rig.flings[0];
    // Outside a frame or event: from the next frame.
    assert!(rig.app.update(|| f.start(1_000.0, FlingAxis::Vertical)));
    assert_eq!(rig.app.update(|| f.start_time_ns()), None);
    let t = rig.tickers[0];
    rig.app.update(|| t.start());
    rig.frame();
    assert_eq!(rig.app.update(|| f.start_time_ns()), Some(rig.now));

    // In a pointer handler: the event's time.
    let made: Rc<Cell<Option<HostFling>>> = Rc::default();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let f = host_fling();
        m.set(Some(f));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.on_tap(root, move || {
                assert!(f.start(2_000.0, FlingAxis::Vertical));
            });
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some());
    app.set_fling_config(HOST);
    let f = made.get().expect("built");
    let touch = |phase, t| PointerEvent::touch(phase, 0, 50.0, 50.0, t);
    app.pointer(touch(PointerPhase::Down, 40 * MS));
    app.pointer(touch(PointerPhase::Up, 47 * MS));
    assert!(app.update(|| f.is_running()));
    assert_eq!(
        app.update(|| f.start_time_ns()),
        Some(47 * MS),
        "the Up's time"
    );
    app.frame(55 * MS);
    assert_eq!(
        app.update(|| f.start_time_ns()),
        Some(47 * MS),
        "kept across a frame"
    );

    // Inside a frame (a ticker's call, as a bounce's throw-back): the frame's time.
    let t = app.update(|| {
        let t = ticker(move |_| {
            assert!(f.start(500.0, FlingAxis::Horizontal));
            false
        });
        t.start();
        t
    });
    // The ticker's only call starts the fling and ends; the frame may draw nothing.
    app.frame(60 * MS);
    assert!(app.update(|| f.is_running()));
    assert_eq!(app.update(|| f.start_time_ns()), Some(60 * MS));
    assert!(!app.update(|| t.is_running()));

    // An event whose time the app cannot trust (over a day after the latest): from the next
    // frame, as a timer counts.
    app.pointer(touch(PointerPhase::Down, 62 * MS));
    app.pointer(touch(PointerPhase::Up, 62 * MS + 2 * 86_400_000 * MS));
    assert!(app.update(|| f.is_running()));
    assert_eq!(app.update(|| f.start_time_ns()), None);
    app.frame(70 * MS);
    assert_eq!(app.update(|| f.start_time_ns()), Some(70 * MS));
}

/// A frame that carries reports makes nothing new: `report_fling` and `sample` write fixed
/// slots and copy values. `framebind-core` cannot count heap operations (it forbids `unsafe`),
/// so the steps that could touch the heap are pinned, as `docs/guides/testing.md` §5 says.
#[test]
fn a_frame_with_reports_makes_nothing_new() {
    let mut rig = Rig::new(2);
    let ia = rig.run(0);
    let ib = rig.run(1);
    let mut travelled = 0.0;
    let mut frame = |rig: &mut Rig| {
        travelled += 8.0;
        rig.report(ia, travelled, 1_000.0, FlingState::Moving);
        rig.report(ib, travelled / 2.0, 500.0, FlingState::Moving);
        rig.now += FRAME;
        let drawn = rig.app.frame(rig.now).expect("the followers tick");
        assert!(drawn.wants_next);
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        rig.app.recycle_scene(drawn.scene);
        seen
    };
    frame(&mut rig);
    frame(&mut rig);
    let seen = frame(&mut rig);
    let nodes = rig.app.live_reactive_nodes();
    let (measures, layouts) = (rig.app.measure_calls(), rig.app.layout_passes());
    for _ in 0..10 {
        assert_eq!(frame(&mut rig), seen, "the same scene, in the same room");
    }
    assert_eq!(
        rig.app.live_reactive_nodes(),
        nodes,
        "no reactive node made"
    );
    assert_eq!(rig.app.measure_calls(), measures);
    assert_eq!(rig.app.layout_passes(), layouts);
    assert_eq!(rig.fling_requests(), [], "no request per frame");
    assert_eq!(rig.seen(1).map(|s| s.speed), Some(500.0));
}

#[test]
fn a_restart_stops_the_old_fling_first() {
    let mut rig = Rig::new(MAX_HOST_FLINGS + 1);
    let a = rig.run(0);
    assert!(rig.start(0, 2_000.0), "a restart under the host curve");
    let requests = rig.fling_requests();
    let [
        PlatformRequest::FlingStop { id: stopped },
        PlatformRequest::FlingStart { id: b, .. },
    ] = requests.as_slice()
    else {
        panic!("a stop, then a start, not {requests:?}");
    };
    assert_eq!(*stopped, a);
    assert_ne!(*b, a);
    rig.report(*b, 5.0, 1_900.0, FlingState::Moving);
    let shown = rig.sample(0);
    rig.report(a, 50.0, 100.0, FlingState::Moving);
    assert_eq!(
        rig.sample(0),
        shown,
        "the old fling's report changes nothing"
    );
    // The old fling's slot is free: with the new one, eight run, and no more.
    for i in 1..MAX_HOST_FLINGS {
        assert!(rig.start(i, 1_000.0), "fling {i}");
    }
    assert!(!rig.start(MAX_HOST_FLINGS, 1_000.0), "all eight slots busy");
}

#[test]
fn a_restart_in_the_same_slot_counts_afresh() {
    let mut rig = Rig::new(1);
    let a = rig.run(0);
    // A report marks the slot; a stop and a start before any frame reuse it.
    rig.report(a, 4.0, 900.0, FlingState::Moving);
    rig.stop(0);
    rig.fling_requests();
    let b = rig.run(0);
    assert_eq!(b.get() & 7, a.get() & 7, "the same slot");
    assert!(rig.frame() && rig.frame());
    assert!(rig.is_running(0), "two silent frames");
    rig.frame();
    assert!(!rig.is_running(0), "dropped on its third silent frame");
    assert_eq!(rig.fling_requests(), [stop_of(b)]);
}

#[test]
fn a_start_reads_the_env_untracked() {
    let mut rig = Rig::new(1);
    let f = rig.flings[0];
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    rig.app.update(move || {
        crate::effect(move || {
            r.set(r.get() + 1);
            let _ = f.start(1_000.0, FlingAxis::Vertical);
        });
    });
    assert_eq!(runs.get(), 1);
    assert!(rig.is_running(0));
    rig.app.set_fling_config(FlingConfig::default());
    rig.app.set_foreground(false);
    assert_eq!(runs.get(), 1, "neither change runs the effect again");
}

#[test]
fn no_fling_starts_in_the_background() {
    let mut rig = Rig::new(1);
    rig.run(0);
    rig.app.set_foreground(false);
    rig.fling_requests();
    let f = rig.flings[0];
    assert!(!rig.app.update(|| f.start(1_000.0, FlingAxis::Vertical)));
    assert_eq!(rig.fling_requests(), [], "nothing queued");
    // The frame a host draws on its way to the background: a throw-back there starts nothing.
    rig.app.update(|| {
        ticker(move |_| {
            assert!(!f.start(1_000.0, FlingAxis::Vertical));
            false
        })
        .start();
    });
    rig.frame();
    assert!(!rig.is_running(0));
    assert_eq!(rig.fling_requests(), []);
    rig.app.set_foreground(true);
    assert!(rig.start(0, 1_000.0), "back in the foreground");
}
