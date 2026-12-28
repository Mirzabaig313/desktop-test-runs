//! The HTTPS card and the HTTPS lab screen's runs, driven through `TestApp` with `TestNative` as
//! the Kotlin half of `framebind.https`: the card shows the status of an answer or a fixed line
//! for an error, the runs send their requests one after another and report the times, and
//! nothing runs at rest.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use accesskit::Role;
use framebind_core::plugin::{PluginError, TestNative};
use framebind_core::{Signal, Warning, signal};
use framebind_test::TestApp;
use framebind_widgets::{SPACE, column, show_when};

use super::{
    PLUGINS, Phone, PluginCall, button_finder, click, line, line_text, phone, plugin_calls,
    press_button, scroll_through,
};
use crate::plugins::https::lab::{REQUESTS, START_WAIT_MS, runs_card};
use crate::plugins::https::{self, Size, https_card};
use crate::tests::support::https_reply;

const CHANNEL: &str = "framebind.https";

/// The measure server's host as the lab start gives it.
const HOST: &str = "localhost:8443";

/// How long a test waits for a worker before it fails instead of hanging; no answer below takes
/// it.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// The body every answer here carries.
const BODY: &[u8] = b"measure body";

/// What the fake clock's step grows by at each read.
const TICK: Duration = Duration::from_millis(1);

thread_local! {
    /// The fake clock's time and its reads so far, on the thread that reads it.
    static CLOCK: Cell<(Duration, u32)> = const { Cell::new((Duration::ZERO, 0)) };
}

/// A clock on each thread of its own whose step grows by [`TICK`] at each read: on a fresh pool
/// thread, the requests of a run, each timed with two reads, take 2, 4, ..., 20 ms, so the
/// median, the least and the most differ.
fn ticking_clock() -> Duration {
    CLOCK.with(|clock| {
        let (now, reads) = clock.get();
        let reads = reads + 1;
        let next = now + TICK * reads;
        clock.set((next, reads));
        next
    })
}

/// The platform half answering every call 200 with [`BODY`].
fn answers_200(native: &TestNative) {
    native.answer(CHANNEL, |_, _| Ok(https_reply(200, BODY)));
}

/// The platform half failing every call with code 1, a connect failure.
fn fails_to_connect(native: &TestNative) {
    native.answer(CHANNEL, |_, _| {
        Err(PluginError::Plugin {
            code: 1,
            message: "a fixed message".to_owned(),
        })
    });
}

/// The card alone, for `host`, with `TestNative` answering as `set_answers` says.
fn card_app(
    host: &'static str,
    set_answers: impl FnOnce(&TestNative),
) -> (TestApp, Arc<TestNative>) {
    TestApp::with_native(
        move || column((https_card(host),)).padding(SPACE.l),
        set_answers,
    )
}

/// The runs card alone, on the fake clock and with a start wait that takes no time, with
/// `TestNative` answering as `set_answers` says.
fn runs_app(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>) {
    TestApp::with_native(
        || column((runs_card(HOST, ticking_clock, |_| {}),)).padding(SPACE.l),
        set_answers,
    )
}

/// Sets a wake hook that tells the test of each value sent to the UI thread.
pub(in crate::tests) fn wake_channel(app: &mut TestApp) -> Receiver<()> {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    app.app_mut().set_wake(Arc::new(move || {
        let tx = tx.lock().unwrap_or_else(PoisonError::into_inner);
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(());
    }));
    rx
}

/// Waits until `read` gives something other than `pending`, settling after each wake, and
/// returns it. The worker may have finished before the wait starts: `read` is looked at first.
pub(in crate::tests) fn wait_until_changed(
    app: &mut TestApp,
    woken: &Receiver<()>,
    pending: &str,
    read: impl Fn(&mut TestApp) -> String,
) -> String {
    loop {
        let now = read(app);
        if now != pending {
            return now;
        }
        woken
            .recv_timeout(HANG_GUARD)
            .expect("the worker's value arrives within the hang guard");
        app.settle();
    }
}

/// The card's line, once the call it started has ended.
fn card_line_after_send(app: &mut TestApp) -> String {
    let woken = wake_channel(app);
    press_button(app, "Send request");
    wait_until_changed(app, &woken, crate::plugins::WAITING, |app| {
        line_text(app, "HTTPS")
    })
}

/// The run line of `size`: the one text whose words (its value in the tree) start with
/// `https size=<name> `.
fn run_line(app: &mut TestApp, size: Size) -> String {
    let prefix = format!("https size={} ", size.name());
    let labels: Vec<String> = app
        .tree()
        .nodes
        .iter()
        .filter_map(|(_, node)| node.value().map(str::to_owned))
        .filter(|label| label.starts_with(&prefix))
        .collect();
    assert_eq!(labels.len(), 1, "one run line for {prefix:?}: {labels:?}");
    labels.into_iter().next().unwrap_or_default()
}

/// Presses the run button of `size` and returns its line once the run has ended.
fn run_and_wait(app: &mut TestApp, size: Size) -> String {
    let woken = wake_channel(app);
    press_button(app, size.button());
    let running = format!("https size={} running", size.name());
    wait_until_changed(app, &woken, &running, |app| run_line(app, size))
}

/// Whether `payload` asks for `path` on the measure server: the wire carries the host and the
/// path as two strings.
fn asks_for(payload: &[u8], path: &str) -> bool {
    let holds = |part: &str| payload.windows(part.len()).any(|w| w == part.as_bytes());
    holds("localhost") && holds(path)
}

/// The warnings of `kind` drained from the app.
fn warned(warnings: &[Warning], kind: &str) -> Option<u64> {
    warnings.iter().find(|w| w.kind == kind).map(|w| w.count)
}

#[test]
fn the_card_shows_the_answers_status() {
    let (mut app, native) = card_app(HOST, answers_200);
    assert_eq!(line_text(&mut app, "HTTPS"), https::NOT_SENT);
    assert_eq!(
        card_line_after_send(&mut app),
        format!("Status 200, {} bytes", BODY.len())
    );
    let calls = plugin_calls(&native);
    assert_eq!(calls.len(), 1, "one GET: {calls:?}");
    assert!(calls[0].sensitive, "the HTTPS channel is sensitive");
    assert!(
        asks_for(&calls[0].payload, "/1mib"),
        "the GET goes to the measure server's small reply"
    );
}

#[test]
fn an_error_shows_a_fixed_line() {
    let (mut app, _native) = card_app(HOST, fails_to_connect);
    let shown = card_line_after_send(&mut app);
    assert_eq!(shown, https::NO_CONNECTION);
    assert!(!shown.contains("localhost"), "no line names the host");
}

#[test]
fn a_bad_host_shows_the_fixed_line() {
    let (mut app, native) = card_app("Bad_Host", answers_200);
    press_button(&mut app, "Send request");
    assert_eq!(line_text(&mut app, "HTTPS"), https::BAD_HOST);
    assert!(plugin_calls(&native).is_empty(), "no call for a bad host");
}

#[test]
fn the_card_rests_after_the_answer() {
    let (mut app, _native) = card_app(HOST, answers_200);
    app.assert_at_rest();
    card_line_after_send(&mut app);
    app.assert_at_rest();
}

#[test]
fn the_runs_report_each_requests_time() {
    let (mut app, native) = runs_app(answers_200);
    assert_eq!(run_line(&mut app, Size::Small), "https size=1mib not run");
    let _ = app.app_mut().take_warnings();
    assert_eq!(
        run_and_wait(&mut app, Size::Small),
        format!(
            "https size=1mib requests={REQUESTS} body_bytes={} median_us=10000 min_us=2000 \
             max_us=20000",
            BODY.len()
        )
    );
    let calls = plugin_calls(&native);
    assert_eq!(calls.len(), REQUESTS, "one call per request: {calls:?}");
    assert!(calls.iter().all(|c| asks_for(&c.payload, "/1mib")));
    let warnings = app.app_mut().take_warnings();
    assert_eq!(warned(&warnings, "HttpsRequests"), Some(REQUESTS as u64));
    assert_eq!(warned(&warnings, "HttpsBodyBytes"), Some(BODY.len() as u64));
    assert_eq!(warned(&warnings, "HttpsMedianUs"), Some(10_000));
    assert_eq!(warned(&warnings, "HttpsMinUs"), Some(2_000));
    assert_eq!(warned(&warnings, "HttpsMaxUs"), Some(20_000));
    app.assert_at_rest();
}

#[test]
fn the_large_run_asks_for_the_large_reply() {
    let (mut app, native) = runs_app(answers_200);
    run_and_wait(&mut app, Size::Large);
    let calls = plugin_calls(&native);
    assert_eq!(calls.len(), REQUESTS);
    assert!(calls.iter().all(|c| asks_for(&c.payload, "/32mib")));
}

#[test]
fn a_failed_run_stops_at_the_first_error() {
    let (mut app, native) = runs_app(fails_to_connect);
    let _ = app.app_mut().take_warnings();
    assert_eq!(
        run_and_wait(&mut app, Size::Large),
        "https size=32mib failed=connect"
    );
    assert_eq!(plugin_calls(&native).len(), 1, "the run stops at the error");
    let warnings = app.app_mut().take_warnings();
    assert_eq!(
        warned(&warnings, "HttpsRequests"),
        None,
        "nothing is logged"
    );
    app.assert_at_rest();
}

#[test]
fn each_run_waits_once_before_its_clock() {
    let start_wait = Duration::from_millis(START_WAIT_MS.into());
    for size in Size::ALL {
        let (tx, waits) = mpsc::channel();
        // Tells of each wait with the clock's reads so far on the worker's thread.
        let wait = move |time: Duration| {
            let _ = tx.send((time, CLOCK.with(|clock| clock.get().1)));
        };
        let (mut app, _native) = TestApp::with_native(
            move || column((runs_card(HOST, ticking_clock, wait),)).padding(SPACE.l),
            answers_200,
        );
        run_and_wait(&mut app, size);
        let waits: Vec<_> = waits.try_iter().collect();
        assert_eq!(waits, [(start_wait, 0)], "{}", size.name());
    }
}

#[test]
fn leaving_during_the_wait_sends_nothing() {
    let (parked, entered) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let wait = move |_: Duration| {
        let _ = parked.send(());
        let gate = gate.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = gate.recv_timeout(HANG_GUARD);
    };
    let open: Cell<Option<Signal<bool>>> = Cell::new(None);
    // Taken by the one build, so only the screen and its run hold the wait's sender.
    let wait = Cell::new(Some(wait));
    let (mut app, native) = TestApp::with_native(
        || {
            let shown = signal(true);
            open.set(Some(shown));
            let screen = move || {
                let wait = wait.take().expect("built once");
                runs_card(HOST, ticking_clock, wait)
            };
            column((show_when(move || shown.get(), screen),)).padding(SPACE.l)
        },
        answers_200,
    );
    press_button(&mut app, Size::Small.button());
    entered
        .recv_timeout(HANG_GUARD)
        .expect("the run reaches its wait within the hang guard");
    assert_eq!(run_line(&mut app, Size::Small), "https size=1mib running");
    assert!(plugin_calls(&native).is_empty(), "no request in the wait");
    let shown = open.get().expect("the root was built");
    app.update(|| shown.set(false));
    app.settle();
    release.send(()).expect("the run waits at the gate");
    // The screen is gone, so the run holds the last sender: it ends when the run does.
    assert_eq!(
        entered.recv_timeout(HANG_GUARD),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the run ends within the hang guard"
    );
    assert!(plugin_calls(&native).is_empty(), "nothing sent after it");
    app.assert_at_rest();
}

/// The id of the next call that reaches the fake native side, which holds it unanswered. The
/// call is made on a pool thread, which wakes nothing on the UI thread, so the test looks until
/// it is there.
fn next_call(native: &TestNative) -> u64 {
    let since = Instant::now();
    loop {
        if let Some(call) = plugin_calls(native).into_iter().next() {
            return call.id;
        }
        assert!(since.elapsed() < HANG_GUARD, "a call within the hang guard");
        std::thread::yield_now();
    }
}

#[test]
fn a_replaced_run_shows_only_the_newest_runs_value() {
    let (mut app, native) = runs_app(|_| {});
    let woken = wake_channel(&mut app);
    let running = "https size=1mib running";
    press_button(&mut app, Size::Small.button());
    let first = next_call(&native);
    while woken.try_recv().is_ok() {}
    // The second tap cancels the first run, whose request is still unanswered, and starts a
    // second run. The first run ends cancelled, and its value is the only one sent to the UI
    // thread: the second run's request waits for its answer.
    press_button(&mut app, Size::Small.button());
    let second = next_call(&native);
    woken
        .recv_timeout(HANG_GUARD)
        .expect("the first run's value arrives within the hang guard");
    app.settle();
    assert_eq!(
        run_line(&mut app, Size::Small),
        running,
        "the replaced run's end is not shown"
    );
    // The first request's answer comes late, after its cancel, and changes nothing; the second
    // run's requests are answered.
    answers_200(&native);
    let bridge = app.app().plugin_bridge();
    bridge.reply(first, Ok(https_reply(200, BODY)));
    bridge.reply(second, Ok(https_reply(200, BODY)));
    let done = wait_until_changed(&mut app, &woken, running, |app| run_line(app, Size::Small));
    assert!(
        done.starts_with("https size=1mib requests="),
        "the second run's value: {done}"
    );
    app.assert_at_rest();
}

/// The platform half of a build that does not allow the measure server: every call refused
/// with code 6.
fn refuses(native: &TestNative) {
    native.answer(CHANNEL, |_, _| {
        Err(PluginError::Plugin {
            code: 6,
            message: "a fixed message".to_owned(),
        })
    });
}

/// The calls of the HTTPS channel that reached the fake native side since the last look: on the
/// Plugins page the Connectivity card asks on its own channel too.
fn https_calls(native: &TestNative) -> Vec<PluginCall> {
    plugin_calls(native)
        .into_iter()
        .filter(|call| call.channel == CHANNEL)
        .collect()
}

/// The Plugins page with `TestNative` answering as `set_answers` says, scrolled until the HTTPS
/// card is in the tree.
fn plugins_page_at_card(set_answers: impl FnOnce(&TestNative)) -> (Phone, Arc<TestNative>) {
    let mut p = phone();
    let native = TestNative::install_with(&mut p.app, set_answers);
    p.open(PLUGINS);
    // The card sits above the live update card, below the fold: scroll a page at a time until
    // it is in the tree.
    let mut shown = false;
    for _ in 0..12 {
        let trees = scroll_through(&mut p, "Plugins", 0);
        shown = trees[0]
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Send request"));
        if shown {
            break;
        }
        scroll_through(&mut p, "Plugins", 1);
    }
    assert!(shown, "a scroll brings the HTTPS card into the tree");
    (p, native)
}

/// Clicks "Send request" on the Plugins page and returns the card's line once the call ended.
fn page_line_after_send(p: &mut Phone) -> String {
    let (tx, woken) = mpsc::channel();
    let tx = Mutex::new(tx);
    p.app.set_wake(Arc::new(move || {
        let tx = tx.lock().unwrap_or_else(PoisonError::into_inner);
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(());
    }));
    click(p, "Send request");
    loop {
        let now = line(p, "HTTPS");
        if now != crate::plugins::WAITING {
            return now;
        }
        woken
            .recv_timeout(HANG_GUARD)
            .expect("the worker's value arrives within the hang guard");
        p.settle();
    }
}

#[test]
fn the_plugins_page_card_shows_the_refusal() {
    let (mut p, native) = plugins_page_at_card(refuses);
    assert_eq!(line(&mut p, "HTTPS"), https::NOT_SENT);
    assert!(https_calls(&native).is_empty(), "no call at page open");
    assert_eq!(page_line_after_send(&mut p), https::REFUSED);
    let calls = https_calls(&native);
    assert_eq!(calls.len(), 1, "one GET: {calls:?}");
    assert!(asks_for(&calls[0].payload, "/1mib"));
    assert!(p.frame().is_none(), "no frame at rest after the line");
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}

#[test]
fn the_plugins_page_card_shows_the_status() {
    let (mut p, native) = plugins_page_at_card(answers_200);
    assert_eq!(
        page_line_after_send(&mut p),
        format!("Status 200, {} bytes", BODY.len())
    );
    assert_eq!(https_calls(&native).len(), 1);
    assert!(p.frame().is_none(), "no frame at rest after the line");
    assert_eq!(p.app.next_deadline_ns(), None, "no timer at rest");
}

#[test]
fn the_lab_screen_holds_the_card_and_runs() {
    let (mut app, _native) = TestApp::with_native(
        || crate::https_lab(HOST, framebind_widgets::SOFT),
        answers_200,
    );
    assert!(app.shows(&button_finder("Send request")));
    for size in Size::ALL {
        assert!(
            app.shows(&button_finder(size.button())),
            "{}",
            size.button()
        );
        assert_eq!(
            run_line(&mut app, size),
            format!("https size={} not run", size.name())
        );
    }
    app.assert_at_rest();
}
