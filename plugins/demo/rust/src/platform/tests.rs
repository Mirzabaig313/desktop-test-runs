//! What a half writes and reads against the crate's own readers and writers, and the engine over
//! a fake source and a fake clock, run by the driver as a host runs a half.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{
    HALF_FAILED_CODE, HalfCall, HalfEvents, HalfReply, PermissionState, PlatformHalf, PluginError,
    Reader, Writer,
};
use framebind_test::plugin::half::{EventLog, HalfDriver};

use super::{
    DEVICE_INFO, DemoEngine, DemoSource, FAIL, NOTIFICATIONS_ACCESS, SLOW, TICK, TICK_INTERVAL_MS,
    read_access_request, read_slow_request, write_access, write_device_info, write_tick,
};
use crate::{CHANNEL, DeviceInfo, MAX_SLOW_MILLIS, decode_device_info, decode_state};

/// A hang guard only: every wait ends by the event it waits for.
const HANG_GUARD: Duration = Duration::from_secs(10);

const STATES: [PermissionState; 4] = [
    PermissionState::Granted,
    PermissionState::Denied,
    PermissionState::Blocked,
    PermissionState::NotDeclared,
];

fn info(model: &str) -> DeviceInfo {
    DeviceInfo {
        model: model.to_owned(),
        os_version: "27.3".to_owned(),
        app_version: "1.0".to_owned(),
    }
}

/// A device of model "Fake" whose notifications are `Denied`, and `Granted` once asked for.
struct FakeDevice;

impl DemoSource for FakeDevice {
    fn device_info(&self) -> Result<DeviceInfo, PluginError> {
        Ok(info("Fake"))
    }

    fn notifications_access(&self, ask: bool) -> Result<PermissionState, PluginError> {
        Ok(if ask {
            PermissionState::Granted
        } else {
            PermissionState::Denied
        })
    }
}

/// An engine on a clock that only the test moves.
fn engine() -> Arc<DemoEngine<FakeDevice>> {
    Arc::new(DemoEngine::with_fake_clock(FakeDevice))
}

fn slow_request(millis: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(millis);
    w.finish()
}

/// The seconds of the ticks that came so far.
fn ticks(log: &EventLog) -> Vec<u64> {
    log.take()
        .iter()
        .map(|sent| {
            assert_eq!(sent.event, TICK);
            seconds(&sent.payload)
        })
        .collect()
}

fn seconds(payload: &[u8]) -> u64 {
    let mut r = Reader::new(payload);
    let seconds = r.u64().expect("a count");
    r.finish().expect("nothing after it");
    seconds
}

#[test]
fn the_numbers_are_the_kotlin_halfs() {
    // `DemoPlugin`'s companion constants.
    assert_eq!(
        (DEVICE_INFO, FAIL, SLOW, NOTIFICATIONS_ACCESS),
        (1, 2, 3, 4)
    );
    assert_eq!((TICK, TICK_INTERVAL_MS), (1, 1_000));
}

#[test]
fn a_written_info_is_read_back() {
    for model in ["", "Fake 1", "Modèle \u{1f600}"] {
        let given = info(model);
        assert_eq!(decode_device_info(&write_device_info(&given)), Ok(given));
    }
}

#[test]
fn a_long_string_is_cut_not_refused() {
    // One byte, then four-byte characters: the 64th ends past the limit.
    let emoji = format!("a{}", "\u{1f600}".repeat(80));
    for (long, kept) in [("m".repeat(256), 256), ("m".repeat(300), 256), (emoji, 253)] {
        let written = write_device_info(&DeviceInfo {
            model: long.clone(),
            os_version: long.clone(),
            app_version: long.clone(),
        });
        let read = decode_device_info(&written).expect("no string is over the limit");
        for cut in [read.model, read.os_version, read.app_version] {
            assert_eq!(cut, long[..kept]);
        }
    }
}

#[test]
fn a_written_access_is_read_back() {
    for state in STATES {
        assert_eq!(decode_state(&write_access(state)), Ok(state));
    }
}

#[test]
fn a_tick_is_one_u64() {
    assert_eq!(write_tick(258), [2, 1, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_request_is_read_strictly() {
    for millis in [0, 1, MAX_SLOW_MILLIS] {
        assert_eq!(read_slow_request(&slow_request(millis)), Ok(millis));
    }
    let mut trailing = slow_request(1);
    trailing.push(0);
    for bad in [
        slow_request(MAX_SLOW_MILLIS + 1),
        slow_request(u32::MAX),
        vec![1, 0, 0],
        trailing,
    ] {
        assert_eq!(read_slow_request(&bad), Err(PluginError::BadMessage));
    }
    assert_eq!(read_access_request(&[0]), Ok(false));
    assert_eq!(read_access_request(&[1]), Ok(true));
    for bad in [&[][..], &[2], &[1, 0]] {
        assert_eq!(read_access_request(bad), Err(PluginError::BadMessage));
    }
}

#[test]
fn the_engine_serves_the_demo_channel() {
    let engine = engine();
    assert_eq!(engine.channel().name(), CHANNEL.name());
    assert_eq!(engine.channel().is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(engine.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(engine.concurrency(), 4);
}

#[test]
fn each_method_has_its_answer() {
    let driver = HalfDriver::new(engine());
    let info_reply = driver.call(DEVICE_INFO, Vec::new()).answer();
    assert_eq!(info_reply, Ok(write_device_info(&info("Fake"))));
    let failure = driver.call(FAIL, Vec::new()).answer();
    assert_eq!(
        failure,
        Err(PluginError::Plugin {
            code: 7,
            message: "demo failure".to_owned(),
        })
    );
    for (ask, state) in [(0, PermissionState::Denied), (1, PermissionState::Granted)] {
        let access = driver.call(NOTIFICATIONS_ACCESS, vec![ask]).answer();
        assert_eq!(access, Ok(write_access(state)));
    }
}

#[test]
fn a_bad_call_is_refused() {
    let driver = HalfDriver::new(engine());
    let slow = driver.call(SLOW, Vec::new()).answer();
    assert_eq!(slow, Err(PluginError::BadMessage));
    let access = driver.call(NOTIFICATIONS_ACCESS, vec![2]).answer();
    assert_eq!(access, Err(PluginError::BadMessage));
    let method = driver.call(5, Vec::new()).answer();
    assert_eq!(method, Err(PluginError::UnknownMethod));
}

#[test]
fn a_sources_failure_is_the_answer() {
    /// A platform with no answer to the one method, and a fault in the other.
    struct Broken;
    impl DemoSource for Broken {
        fn device_info(&self) -> Result<DeviceInfo, PluginError> {
            Err(PluginError::Missing)
        }
        fn notifications_access(&self, _: bool) -> Result<PermissionState, PluginError> {
            panic!("a source's fault")
        }
    }
    let driver = HalfDriver::new(Arc::new(DemoEngine::new(Broken)));
    let info = driver.call(DEVICE_INFO, Vec::new()).answer();
    assert_eq!(info, Err(PluginError::Missing));
    let access = driver.call(NOTIFICATIONS_ACCESS, vec![0]).answer();
    assert!(matches!(access, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE));
}

#[test]
fn slow_answers_after_its_time() {
    let engine = engine();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let ticket = driver.call(SLOW, slow_request(5_000));
    engine.wait_for_waits(1);
    engine.advance_and_look(4_999);
    // Another call is answered meanwhile, on another thread.
    assert!(driver.call(DEVICE_INFO, Vec::new()).answer().is_ok());
    assert_eq!(ticket.try_answer(), None);
    engine.advance(1);
    assert_eq!(ticket.answer(), Ok(Vec::new()));
}

#[test]
fn a_cancelled_slow_ends_unanswered() {
    let engine = engine();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let cancelled = driver.call(SLOW, slow_request(MAX_SLOW_MILLIS));
    engine.wait_for_waits(1);
    let kept = driver.call(SLOW, slow_request(MAX_SLOW_MILLIS));
    engine.wait_for_waits(2);
    driver.cancel(&cancelled);
    // The clock stands still: only the cancel ends it.
    engine.wait_for_slow_calls(1);
    assert_eq!(cancelled.try_answer(), None);
    assert_eq!(kept.try_answer(), None);
    engine.advance(MAX_SLOW_MILLIS);
    assert_eq!(kept.answer(), Ok(Vec::new()));
    driver.wait_for_calls();
    assert_eq!(cancelled.try_answer(), None);
}

/// Runs `work` on another thread, and waits for its end with the hang guard.
fn in_time(what: &str, work: impl FnOnce() + Send + 'static) {
    let (done_to, done) = mpsc::channel();
    thread::spawn(move || {
        work();
        let _ = done_to.send(());
    });
    done.recv_timeout(HANG_GUARD).expect(what);
}

/// A `slow` made by hand, whose answer arrives on the receiver.
fn slow_by_hand(id: u64, is_cancelled: bool) -> (HalfCall, Receiver<Result<Vec<u8>, PluginError>>) {
    let (answer_to, answer) = mpsc::channel();
    let reply = HalfReply::new(
        id,
        false,
        Arc::new(is_cancelled.into()),
        Arc::new(move |_, result| {
            let _ = answer_to.send(result);
        }),
    );
    let call = HalfCall::new(id, SLOW, false, slow_request(MAX_SLOW_MILLIS), reply);
    (call, answer)
}

#[test]
fn a_slow_cancelled_early_never_waits() {
    // The host's cancel came before the call was noted: only its flag says so.
    let engine = engine();
    let (call, answer) = slow_by_hand(1, true);
    let runs = Arc::clone(&engine);
    in_time("the call returns with the clock still", move || {
        runs.cancel(1);
        runs.call(call);
    });
    assert!(answer.try_recv().is_err());
}

#[test]
fn a_close_ends_every_slow_call() {
    let engine = engine();
    let (call, answer) = slow_by_hand(1, false);
    let runs = Arc::clone(&engine);
    let running = thread::spawn(move || runs.call(call));
    engine.wait_for_waits(1);
    // By hand: the driver's close runs the call's `cancel` first.
    engine.close();
    let ended = answer.recv_timeout(HANG_GUARD);
    assert_eq!(ended, Ok(Err(PluginError::Cancelled)));
    running.join().expect("the call returned");
}

#[test]
fn a_slow_call_waits_on_the_real_clock() {
    // Neither needs time to pass: one has none to wait, and a cancel ends the other.
    let engine = Arc::new(DemoEngine::new(FakeDevice));
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let at_once = driver.call(SLOW, slow_request(0)).answer();
    assert_eq!(at_once, Ok(Vec::new()));
    let cancelled = driver.call(SLOW, slow_request(MAX_SLOW_MILLIS));
    engine.wait_for_slow_calls(1);
    driver.cancel(&cancelled);
    driver.wait_for_calls();
    assert_eq!(cancelled.try_answer(), None);
}

#[test]
fn a_real_wait_says_how_it_ended() {
    let shared = DemoEngine::new(FakeDevice).shared.clone();
    let (state, passed) = shared.wait_millis(shared.lock(), 0, |_| false);
    assert!(passed, "the time passed");
    let (state, passed) = shared.wait_millis(state, MAX_SLOW_MILLIS, |_| true);
    assert!(!passed, "it was done");
    drop(state);
}

#[test]
fn a_tick_comes_each_second() {
    let engine = engine();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let log = driver.listen();
    engine.wait_for_waits(1);
    engine.advance_and_look(999);
    assert_eq!(ticks(&log), []);
    engine.advance(1);
    for waits in 2..4 {
        engine.wait_for_waits(waits);
        engine.advance(TICK_INTERVAL_MS);
    }
    engine.wait_for_waits(4);
    assert_eq!(ticks(&log), [1, 2, 3]);
}

/// An emitter of the test's own: the driver drops an event while nobody listens.
fn recording_events() -> (HalfEvents, Receiver<u64>) {
    let (tick_to, sent) = mpsc::channel();
    let events = HalfEvents::new(Arc::new(move |_, payload: Vec<u8>| {
        let _ = tick_to.send(seconds(&payload));
    }));
    (events, sent)
}

#[test]
fn no_tick_comes_after_its_end() {
    let ends: [fn(&DemoEngine<FakeDevice>); 2] = [DemoEngine::unlisten, DemoEngine::close];
    for end in ends {
        let engine = engine();
        let (events, sent) = recording_events();
        engine.listen(events);
        engine.wait_for_waits(1);
        end(&engine);
        engine.advance(10 * TICK_INTERVAL_MS);
        engine.wait_for_tick_threads(0);
        assert_eq!(sent.try_iter().count(), 0);
        assert_eq!(engine.tick_threads_made(), 1);
    }
}

#[test]
fn a_dropped_engine_ends_its_thread() {
    let engine = engine();
    let (events, sent) = recording_events();
    engine.listen(events);
    engine.wait_for_waits(1);
    drop(engine);
    // The sender drops with the thread's own copy of it, and only then.
    let end = sent.recv_timeout(HANG_GUARD);
    assert_eq!(end, Err(mpsc::RecvTimeoutError::Disconnected));
}

#[test]
fn a_relisten_takes_the_thread_over() {
    let engine = engine();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let first = driver.listen();
    for waits in 1..=2 {
        engine.wait_for_waits(waits);
        engine.advance(TICK_INTERVAL_MS);
    }
    engine.wait_for_waits(3);
    assert_eq!(ticks(&first), [1, 2]);
    engine.advance(600);
    // The thread stands between the end of its watch and its look for another one.
    let (parked, go) = engine.park_tick_thread();
    driver.unlisten();
    parked
        .recv_timeout(HANG_GUARD)
        .expect("the thread saw the end");
    let second = driver.listen();
    driver.wait_for_hooks();
    go.send(()).expect("the thread is parked");
    engine.wait_for_waits(4);
    assert_eq!(engine.tick_threads_made(), 1, "one thread serves both");
    engine.advance_and_look(999);
    assert_eq!(ticks(&second), [], "a whole interval first");
    engine.advance(1);
    engine.wait_for_waits(5);
    assert_eq!(ticks(&second), [1], "the count starts over");
}

#[test]
fn a_new_listener_counts_from_the_start() {
    // The thread waits for the first one's tick when the second one takes its place.
    let engine = engine();
    let (first_events, first) = recording_events();
    let (second_events, second) = recording_events();
    engine.listen(first_events);
    engine.wait_for_waits(1);
    engine.advance(TICK_INTERVAL_MS);
    engine.wait_for_waits(2);
    engine.advance(600);
    engine.listen(second_events);
    engine.wait_for_waits(3);
    engine.advance(TICK_INTERVAL_MS);
    engine.wait_for_waits(4);
    assert_eq!(first.try_iter().collect::<Vec<_>>(), [1]);
    assert_eq!(second.try_iter().collect::<Vec<_>>(), [1]);
    assert_eq!(engine.tick_threads_made(), 1);
}

#[test]
fn a_listen_after_the_end_ticks_again() {
    let engine = engine();
    for made in 1..=2 {
        let (events, sent) = recording_events();
        engine.listen(events);
        engine.wait_for_waits(2 * made - 1);
        engine.advance(TICK_INTERVAL_MS);
        engine.wait_for_waits(2 * made);
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [1]);
        engine.unlisten();
        engine.wait_for_tick_threads(0);
        assert_eq!(engine.tick_threads_made(), made);
    }
}

/// An emitter that says it is entered, then waits for `go`, and notes the order of its end.
fn parked_events(steps: &Arc<Mutex<Vec<&'static str>>>) -> (HalfEvents, Receiver<()>, Sender<()>) {
    let (entered_to, entered) = mpsc::channel();
    let (go, go_from) = mpsc::channel::<()>();
    let go_from = Mutex::new(go_from);
    let steps = Arc::clone(steps);
    let events = HalfEvents::new(Arc::new(move |_, _| {
        let _ = entered_to.send(());
        let go = go_from.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = go.recv_timeout(HANG_GUARD);
        note(&steps, "the tick is sent");
    }));
    (events, entered, go)
}

fn note(steps: &Mutex<Vec<&'static str>>, step: &'static str) {
    let mut steps = steps.lock().unwrap_or_else(PoisonError::into_inner);
    steps.push(step);
}

fn steps_so_far(steps: &Mutex<Vec<&'static str>>) -> usize {
    steps.lock().unwrap_or_else(PoisonError::into_inner).len()
}

#[test]
fn an_unlisten_waits_for_the_tick_sent() {
    let engine = engine();
    let steps = Arc::default();
    let (events, entered, go) = parked_events(&steps);
    engine.listen(events);
    engine.wait_for_waits(1);
    engine.advance(TICK_INTERVAL_MS);
    entered
        .recv_timeout(HANG_GUARD)
        .expect("the tick is being sent");
    let cancels = Arc::clone(&engine);
    in_time("the tick is sent with the lock free", move || {
        cancels.cancel(1);
    });
    assert_eq!(steps_so_far(&steps), 0, "it is still being sent");
    let waits = engine.tell_when_waiting_for_a_tick();
    let control = {
        let (engine, steps) = (Arc::clone(&engine), Arc::clone(&steps));
        thread::spawn(move || {
            engine.unlisten();
            note(&steps, "the unlisten returned");
        })
    };
    waits
        .recv_timeout(HANG_GUARD)
        .expect("the unlisten waits for the tick");
    go.send(()).expect("the emitter waits");
    control.join().expect("the unlisten returned");
    let steps = steps.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*steps, ["the tick is sent", "the unlisten returned"]);
}

#[test]
fn a_held_tick_holds_up_no_slow_call() {
    let engine = engine();
    let steps = Arc::default();
    let (events, entered, go) = parked_events(&steps);
    engine.listen(events);
    engine.wait_for_waits(1);
    engine.advance(TICK_INTERVAL_MS);
    entered
        .recv_timeout(HANG_GUARD)
        .expect("the tick is being sent");
    let (call, answer) = slow_by_hand(1, false);
    let runs = Arc::clone(&engine);
    let running = thread::spawn(move || runs.call(call));
    engine.wait_for_waits(2);
    let closes = Arc::clone(&engine);
    let control = thread::spawn(move || closes.close());
    let ended = answer.recv_timeout(HANG_GUARD);
    assert_eq!(ended, Ok(Err(PluginError::Cancelled)));
    assert_eq!(steps_so_far(&steps), 0, "the tick is still being sent");
    go.send(()).expect("the emitter waits");
    control.join().expect("the close returned");
    running.join().expect("the call returned");
}

#[test]
fn a_panicking_emitter_ends_nothing() {
    let engine = engine();
    engine.listen(HalfEvents::new(Arc::new(|_, _| panic!("a host's fault"))));
    engine.wait_for_waits(1);
    engine.advance(TICK_INTERVAL_MS);
    // The thread caught it and waits for the next tick.
    engine.wait_for_waits(2);
    let (events, sent) = recording_events();
    engine.unlisten();
    engine.listen(events);
    engine.wait_for_waits(3);
    engine.advance(TICK_INTERVAL_MS);
    engine.wait_for_waits(4);
    assert_eq!(sent.try_iter().collect::<Vec<_>>(), [1]);
}

#[test]
fn the_hooks_return_while_the_source_blocks() {
    /// Says it is asked, then waits for `go`, as a dialog that waits for the user.
    struct Asking(Mutex<(Sender<()>, Receiver<()>)>);
    impl DemoSource for Asking {
        fn device_info(&self) -> Result<DeviceInfo, PluginError> {
            Err(PluginError::Missing)
        }
        fn notifications_access(&self, _: bool) -> Result<PermissionState, PluginError> {
            let ends = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = ends.0.send(());
            let _ = ends.1.recv_timeout(HANG_GUARD);
            Ok(PermissionState::Granted)
        }
    }
    let (asked_to, asked) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    let source = Asking(Mutex::new((asked_to, go_from)));
    let driver = HalfDriver::new(Arc::new(DemoEngine::new(source)));
    let ticket = driver.call(NOTIFICATIONS_ACCESS, vec![1]);
    asked.recv_timeout(HANG_GUARD).expect("the source is asked");
    // The others are answered while the dialog is up.
    assert!(driver.call(FAIL, Vec::new()).answer().is_err());
    driver.cancel(&ticket);
    driver.close();
    driver.wait_for_hooks();
    go.send(()).expect("the source waits");
    driver.wait_for_calls();
    assert_eq!(ticket.try_answer(), None);
}

#[test]
fn an_engines_debug_shows_no_device() {
    assert_eq!(
        format!("{:?}", engine()),
        "DemoEngine { ticking: false, slow_calls: 0, .. }"
    );
}
