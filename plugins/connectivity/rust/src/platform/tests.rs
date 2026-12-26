//! The wire a half writes and reads against the vectors, and the engine over a fake source, run
//! by the driver as a host runs a half.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HALF_FAILED_CODE, HalfEvents, PlatformHalf, PluginError};
use framebind_test::plugin::half::{EventLog, HalfDriver};

use super::{CHANGED, ConnectivityEngine, NetworkSource, OnChange, STATE};
use super::{read_state_request, write_state};
use crate::tests::vectors::{bytes, state, vectors};
use crate::{CHANNEL, Connectivity, NetworkKind};

/// A hang guard only: every wait ends by the event it waits for.
const HANG_GUARD: Duration = Duration::from_secs(10);

const WIFI: Connectivity = Connectivity::new(true, false, NetworkKind::Wifi);
const CELLULAR: Connectivity = Connectivity::new(true, true, NetworkKind::Cellular);
const OFFLINE: Connectivity = Connectivity::new(false, false, NetworkKind::None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the fake's next `start` goes.
#[derive(Clone, Copy, Default)]
enum Start {
    #[default]
    Quiet,
    /// Reports this from another thread and returns after that callback did.
    Reports(Connectivity),
    Fails,
    Panics,
}

#[derive(Default)]
struct SourceState {
    /// What `read` answers; `None` is a platform with no answer.
    now: Option<Connectivity>,
    reads: usize,
    next_start: Start,
    /// Every callback given to a start, kept past its stop.
    callbacks: Vec<OnChange>,
    running: usize,
    most_running: usize,
    stops: usize,
    /// The stops that were entered, returned or not.
    stops_entered: usize,
    in_callback: usize,
    /// What the next `read` reports, before it returns its own answer.
    report_in_read: Option<Option<Connectivity>>,
}

/// A platform's network, driven by the test. As Windows' `CancelMibChangeNotify2`, its stop
/// waits for a callback in flight.
#[derive(Default)]
struct FakeNetwork {
    state: Mutex<SourceState>,
    changed: Condvar,
}

impl FakeNetwork {
    fn at(now: Connectivity) -> Arc<FakeNetwork> {
        let network = Arc::new(FakeNetwork::default());
        lock(&network.state).now = Some(now);
        network
    }

    /// Waits until `ready`, with a hang guard.
    fn wait_until(&self, what: &str, ready: impl Fn(&SourceState) -> bool) {
        let (state, waited) = self
            .changed
            .wait_timeout_while(lock(&self.state), HANG_GUARD, |state| !ready(state))
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{what}");
    }

    /// Runs the callback of start number `start` on this thread, `before` it once it is in
    /// flight.
    fn report_after(&self, start: usize, now: Option<Connectivity>, before: impl FnOnce()) {
        let mut state = lock(&self.state);
        state.in_callback += 1;
        let callback = Arc::clone(&state.callbacks[start]);
        drop(state);
        before();
        callback(now);
        lock(&self.state).in_callback -= 1;
        self.changed.notify_all();
    }

    fn report(&self, start: usize, now: Connectivity) {
        self.report_after(start, Some(now), || {});
    }

    /// The platform of start number `start` no longer knows the state.
    fn report_unknown(&self, start: usize) {
        self.report_after(start, None, || {});
    }

    fn next_start(&self, start: Start) {
        lock(&self.state).next_start = start;
    }

    /// How many starts, stops and reads there were.
    fn counts(&self) -> (usize, usize, usize) {
        let state = lock(&self.state);
        (state.callbacks.len(), state.stops, state.reads)
    }
}

/// The engine's end of the fake.
struct FakeSource(Arc<FakeNetwork>);

impl NetworkSource for FakeSource {
    fn read(&self) -> Result<Connectivity, PluginError> {
        let mut state = lock(&self.0.state);
        state.reads += 1;
        let answer = state.now.ok_or(PluginError::Missing);
        let report = state.report_in_read.take();
        drop(state);
        if let Some(now) = report {
            self.0.report_after(0, now, || {});
        }
        answer
    }

    fn start(&self, on_change: OnChange) -> Result<(), PluginError> {
        let mut state = lock(&self.0.state);
        let start = std::mem::take(&mut state.next_start);
        state.callbacks.push(Arc::clone(&on_change));
        match start {
            Start::Fails => return Err(PluginError::Missing),
            Start::Panics => {
                drop(state);
                panic!("a source's fault");
            }
            Start::Quiet | Start::Reports(_) => {}
        }
        state.running += 1;
        state.most_running = state.most_running.max(state.running);
        drop(state);
        if let Start::Reports(now) = start {
            let (done, reported) = mpsc::channel();
            thread::spawn(move || {
                on_change(Some(now));
                let _ = done.send(());
            });
            reported
                .recv_timeout(HANG_GUARD)
                .expect("the callback returns while the start runs");
        }
        Ok(())
    }

    fn stop(&self) {
        lock(&self.0.state).stops_entered += 1;
        self.0.changed.notify_all();
        self.0
            .wait_until("the callback returns while the stop waits", |state| {
                state.in_callback == 0
            });
        let mut state = lock(&self.0.state);
        state.running -= 1;
        state.stops += 1;
    }
}

fn engine(network: &Arc<FakeNetwork>) -> Arc<ConnectivityEngine<FakeSource>> {
    Arc::new(ConnectivityEngine::new(FakeSource(Arc::clone(network))))
}

fn driver(network: &Arc<FakeNetwork>) -> HalfDriver {
    HalfDriver::new(engine(network))
}

/// Listens, and waits for the engine's `listen` to return.
fn watch(driver: &HalfDriver) -> EventLog {
    let log = driver.listen();
    driver.wait_for_hooks();
    log
}

/// The states of the `CHANGED` events that came so far.
fn changes(log: &EventLog) -> Vec<Vec<u8>> {
    log.take()
        .into_iter()
        .map(|sent| {
            assert_eq!(sent.event, CHANGED);
            sent.payload
        })
        .collect()
}

#[test]
fn the_numbers_are_the_vectors() {
    // `state (1)` and `changed (1)` in the vectors' header.
    assert_eq!((STATE, CHANGED), (1, 1));
}

#[test]
fn a_state_is_written_as_its_vector() {
    let (valid, _) = vectors();
    let written: Vec<_> = valid.iter().filter(|v| v.name != "state").collect();
    assert_eq!(written.len(), 11, "every reply and event line");
    for v in written {
        assert_eq!(write_state(state(v.fields)), bytes(v.hex), "{}", v.line);
    }
}

#[test]
fn a_state_request_has_no_payload() {
    let (valid, invalid) = vectors();
    let accepted: Vec<_> = valid.iter().filter(|v| v.name == "state").collect();
    let refused: Vec<_> = invalid.iter().filter(|v| v.name == "state").collect();
    assert_eq!((accepted.len(), refused.len()), (1, 1));
    assert_eq!(read_state_request(&bytes(accepted[0].hex)), Ok(()));
    assert_eq!(refused[0].reason, "BadMessage");
    assert_eq!(
        read_state_request(&bytes(refused[0].hex)),
        Err(PluginError::BadMessage)
    );
}

#[test]
fn the_engine_serves_the_plugins_channel() {
    let engine = engine(&FakeNetwork::at(WIFI));
    assert_eq!(engine.channel().name(), CHANNEL.name());
    assert_eq!(engine.channel().is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(engine.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(engine.concurrency(), 1);
}

#[test]
fn an_unwatched_state_reads_the_source() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    for _ in 0..2 {
        let answer = driver.call(STATE, Vec::new()).answer();
        assert_eq!(answer, Ok(write_state(WIFI)));
    }
    assert_eq!(network.counts(), (0, 0, 2), "one read each, no start");
}

#[test]
fn a_failed_read_answers_its_error() {
    let driver = driver(&Arc::new(FakeNetwork::default()));
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
}

#[test]
fn a_bad_call_is_refused_unread() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    let payload = driver.call(STATE, vec![0]).answer();
    assert_eq!(payload, Err(PluginError::BadMessage));
    let method = driver.call(STATE + 1, Vec::new()).answer();
    assert_eq!(method, Err(PluginError::UnknownMethod));
    assert_eq!(network.counts(), (0, 0, 0));
}

#[test]
fn a_watched_state_is_the_last_report() {
    let network = FakeNetwork::at(OFFLINE);
    let driver = driver(&network);
    let _log = watch(&driver);
    let before = driver.call(STATE, Vec::new()).answer();
    assert_eq!(before, Ok(write_state(OFFLINE)), "read: no report came");
    network.report(0, CELLULAR);
    let after = driver.call(STATE, Vec::new()).answer();
    assert_eq!(after, Ok(write_state(CELLULAR)));
    assert_eq!(network.counts(), (1, 0, 1), "only the first was read");
    driver.unlisten();
    driver.wait_for_hooks();
    let unwatched = driver.call(STATE, Vec::new()).answer();
    assert_eq!(unwatched, Ok(write_state(OFFLINE)), "read again");
}

#[test]
fn an_unknown_state_answers_missing() {
    let network = FakeNetwork::at(OFFLINE);
    let driver = driver(&network);
    let _log = watch(&driver);
    let ask = || driver.call(STATE, Vec::new()).answer();
    network.report(0, WIFI);
    network.report_unknown(0);
    assert_eq!(ask(), Err(PluginError::Missing), "not the old report");
    network.report(0, CELLULAR);
    assert_eq!(ask(), Ok(write_state(CELLULAR)), "known again");
    assert_eq!(network.counts(), (1, 0, 0), "nothing was read");
}

#[test]
fn an_unknown_first_report_answers_missing() {
    let network = FakeNetwork::at(OFFLINE);
    let driver = driver(&network);
    let log = watch(&driver);
    network.report_unknown(0);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
    assert_eq!(changes(&log), Vec::<Vec<u8>>::new());
    assert_eq!(network.counts(), (1, 0, 0));
}

#[test]
fn an_unknown_state_sends_no_event() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    let log = watch(&driver);
    network.report(0, WIFI);
    assert_eq!(changes(&log), [write_state(WIFI)]);
    network.report_unknown(0);
    assert_eq!(changes(&log), Vec::<Vec<u8>>::new(), "the wire has none");
    network.report(0, WIFI);
    assert_eq!(changes(&log), Vec::<Vec<u8>>::new(), "the app has it");
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(write_state(WIFI)));
    network.report_unknown(0);
    network.report(0, CELLULAR);
    assert_eq!(changes(&log), [write_state(CELLULAR)]);
}

#[test]
fn a_report_during_a_read_wins() {
    for (report, expected) in [
        (Some(CELLULAR), Ok(write_state(CELLULAR))),
        (None, Err(PluginError::Missing)),
    ] {
        let network = FakeNetwork::at(OFFLINE);
        let driver = driver(&network);
        let _log = watch(&driver);
        lock(&network.state).report_in_read = Some(report);
        let answer = driver.call(STATE, Vec::new()).answer();
        assert_eq!(answer, expected, "the report is newer than the read");
        assert_eq!(network.counts(), (1, 0, 1));
    }
}

#[test]
fn only_a_change_sends_an_event() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    let log = watch(&driver);
    for now in [WIFI, WIFI, CELLULAR, CELLULAR, WIFI] {
        network.report(0, now);
    }
    let sent = [WIFI, CELLULAR, WIFI].map(write_state);
    assert_eq!(changes(&log), sent);
}

#[test]
fn a_change_while_unwatched_sends_nothing() {
    let network = FakeNetwork::at(WIFI);
    let engine = engine(&network);
    // An emitter of the test's own: the driver drops an event while nobody listens.
    let (event_to, sent) = mpsc::channel();
    engine.listen(HalfEvents::new(Arc::new(move |event, _| {
        let _ = event_to.send(event);
    })));
    engine.unlisten();
    network.report(0, CELLULAR);
    assert_eq!(sent.try_iter().count(), 0);
}

#[test]
fn every_watch_sends_its_first_report() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    for start in 0..2 {
        let log = watch(&driver);
        network.report(start, WIFI);
        assert_eq!(changes(&log), [write_state(WIFI)], "watch {start}");
        driver.unlisten();
        driver.wait_for_hooks();
    }
}

#[test]
fn close_stops_a_started_source_once() {
    let network = FakeNetwork::at(WIFI);
    let watched = driver(&network);
    let _log = watch(&watched);
    watched.close();
    watched.wait_for_hooks();
    assert_eq!(network.counts(), (1, 1, 0));

    let network = FakeNetwork::at(WIFI);
    let ended = driver(&network);
    let _log = watch(&ended);
    ended.unlisten();
    ended.close();
    ended.wait_for_hooks();
    assert_eq!(network.counts(), (1, 1, 0), "the unlisten stopped it");

    let network = FakeNetwork::at(WIFI);
    let unwatched = driver(&network);
    unwatched.close();
    unwatched.wait_for_hooks();
    assert_eq!(network.counts(), (0, 0, 0), "nothing was started");
}

#[test]
fn a_quick_relisten_runs_one_source() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    let _first = driver.listen();
    driver.unlisten();
    let second = driver.listen();
    driver.wait_for_hooks();
    assert_eq!(network.counts(), (2, 1, 0));
    assert_eq!(lock(&network.state).most_running, 1, "never two at once");
    // The platform had a report of the first start queued before its stop.
    network.report(0, CELLULAR);
    assert_eq!(changes(&second), Vec::<Vec<u8>>::new());
    network.report(1, WIFI);
    assert_eq!(changes(&second), [write_state(WIFI)]);
}

#[test]
fn a_stop_may_wait_for_a_callback() {
    let network = FakeNetwork::at(WIFI);
    let driver = driver(&network);
    let log = watch(&driver);
    let (in_flight_to, in_flight) = mpsc::channel();
    let reporter = {
        let network = Arc::clone(&network);
        thread::spawn(move || {
            network.report_after(0, Some(CELLULAR), || {
                let _ = in_flight_to.send(());
                // The callback reaches the engine only once the stop waits for it.
                network.wait_until("the stop runs", |state| state.stops_entered == 1);
            });
        })
    };
    in_flight
        .recv_timeout(HANG_GUARD)
        .expect("the callback is in flight");
    driver.unlisten();
    driver.wait_for_hooks();
    reporter.join().expect("the callback returned");
    assert_eq!(network.counts(), (1, 1, 0));
    assert_eq!(changes(&log), Vec::<Vec<u8>>::new());
}

#[test]
fn a_start_may_wait_for_a_callback() {
    let network = FakeNetwork::at(WIFI);
    network.next_start(Start::Reports(CELLULAR));
    let driver = driver(&network);
    let log = watch(&driver);
    assert_eq!(changes(&log), [write_state(CELLULAR)]);
}

#[test]
fn a_failed_start_is_not_stopped() {
    let network = FakeNetwork::at(WIFI);
    network.next_start(Start::Fails);
    let driver = driver(&network);
    let log = watch(&driver);
    network.report(0, CELLULAR);
    assert_eq!(changes(&log), Vec::<Vec<u8>>::new());
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(write_state(WIFI)), "read from the source");
    driver.unlisten();
    let _log = watch(&driver);
    assert_eq!(network.counts(), (2, 0, 1), "the next listen starts again");
}

#[test]
fn a_panicking_start_is_not_stopped() {
    let network = FakeNetwork::at(WIFI);
    network.next_start(Start::Panics);
    let engine = engine(&network);
    let events = || HalfEvents::new(Arc::new(|_, _| {}));
    let start = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.listen(events());
    }));
    assert!(start.is_err(), "the host catches it");
    engine.unlisten();
    assert_eq!(network.counts(), (1, 0, 0));
    engine.listen(events());
    engine.close();
    assert_eq!(network.counts(), (2, 1, 0));
}

/// An emitter that says it is entered, then waits for `go`, and notes the order of its end.
fn parked_events(steps: &Arc<Mutex<Vec<&'static str>>>) -> (HalfEvents, Receiver<()>, Sender<()>) {
    let (entered_to, entered) = mpsc::channel();
    let (go, go_from) = mpsc::channel::<()>();
    let go_from = Mutex::new(go_from);
    let steps = Arc::clone(steps);
    let events = HalfEvents::new(Arc::new(move |_, _| {
        let _ = entered_to.send(());
        let _ = lock(&go_from).recv_timeout(HANG_GUARD);
        lock(&steps).push("the event is sent");
    }));
    (events, entered, go)
}

#[test]
fn an_unlisten_waits_for_the_event_being_sent() {
    let network = FakeNetwork::at(WIFI);
    let engine = engine(&network);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let (events, entered, go) = parked_events(&steps);
    engine.listen(events);
    let reporter = {
        let network = Arc::clone(&network);
        thread::spawn(move || network.report(0, CELLULAR))
    };
    entered
        .recv_timeout(HANG_GUARD)
        .expect("the event is being sent");
    let (waits_to, waits) = mpsc::channel();
    engine.tell_when_waiting(waits_to);
    let control = {
        let (engine, steps) = (Arc::clone(&engine), Arc::clone(&steps));
        thread::spawn(move || {
            engine.unlisten();
            lock(&steps).push("the unlisten returned");
        })
    };
    waits
        .recv_timeout(HANG_GUARD)
        .expect("the unlisten waits for the event");
    assert_eq!(network.counts(), (1, 0, 0), "the source is not stopped");
    go.send(()).expect("the emitter waits");
    control.join().expect("the unlisten returned");
    reporter.join().expect("the callback returned");
    assert_eq!(
        *lock(&steps),
        ["the event is sent", "the unlisten returned"]
    );
}

#[test]
fn two_reports_are_sent_one_by_one() {
    let network = FakeNetwork::at(WIFI);
    let engine = engine(&network);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let (events, entered, go) = parked_events(&steps);
    engine.listen(events);
    let report = |now| {
        let network = Arc::clone(&network);
        thread::spawn(move || network.report(0, now))
    };
    let first = report(CELLULAR);
    entered
        .recv_timeout(HANG_GUARD)
        .expect("the first event is being sent");
    let (waits_to, waits) = mpsc::channel();
    engine.tell_when_waiting(waits_to);
    let second = report(WIFI);
    waits
        .recv_timeout(HANG_GUARD)
        .expect("the second report waits");
    assert!(entered.try_recv().is_err(), "one event at a time");
    for _ in 0..2 {
        go.send(()).expect("the emitter waits");
    }
    first.join().expect("the first report returned");
    second.join().expect("the second report returned");
    assert_eq!(lock(&steps).len(), 2, "both are sent");
}

#[test]
fn a_panicking_emitter_blocks_no_unlisten() {
    let network = FakeNetwork::at(WIFI);
    let engine = engine(&network);
    engine.listen(HalfEvents::new(Arc::new(|_, _| panic!("a host's fault"))));
    let callback = Arc::clone(&lock(&network.state).callbacks[0]);
    let sent = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(Some(WIFI))));
    assert!(sent.is_err());
    let (done, unlistened) = mpsc::channel();
    let ends = Arc::clone(&engine);
    thread::spawn(move || {
        ends.unlisten();
        let _ = done.send(());
    });
    unlistened
        .recv_timeout(HANG_GUARD)
        .expect("the unlisten returns");
}

#[test]
fn a_panicking_read_fails_its_call() {
    struct Broken;
    impl NetworkSource for Broken {
        fn read(&self) -> Result<Connectivity, PluginError> {
            panic!("a source's fault")
        }
        fn start(&self, _: OnChange) -> Result<(), PluginError> {
            Ok(())
        }
        fn stop(&self) {}
    }
    let driver = HalfDriver::new(Arc::new(ConnectivityEngine::new(Broken)));
    for _ in 0..2 {
        let answer = driver.call(STATE, Vec::new()).answer();
        assert!(
            matches!(answer, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE)
        );
    }
}

#[test]
fn an_engines_debug_shows_no_state() {
    let engine = engine(&FakeNetwork::at(WIFI));
    assert_eq!(
        format!("{engine:?}"),
        "ConnectivityEngine { watching: false, .. }"
    );
}
