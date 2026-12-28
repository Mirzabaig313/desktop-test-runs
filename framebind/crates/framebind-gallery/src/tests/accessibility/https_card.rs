//! The HTTPS card and the lab screen's runs, with `TestNative` as the platform half.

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
use crate::tests::support::{self, https_reply};

const CHANNEL: &str = "framebind.https";

const HOST: &str = "localhost:8443";

/// How long a test waits for a worker before it fails.
const HANG_GUARD: Duration = Duration::from_secs(10);

const BODY: &[u8] = b"measure body";

/// How much the fake clock's step grows at each read.
const TICK: Duration = Duration::from_millis(1);

thread_local! {
    /// The fake clock's time and the number of its reads.
    static CLOCK: Cell<(Duration, u32)> = const { Cell::new((Duration::ZERO, 0)) };
}

/// A clock for each thread. A run reads it twice per request, so its requests take 2, 4, ..., 20
/// ms, and the median, the least and the most differ.
fn ticking_clock() -> Duration {
    CLOCK.with(|clock| {
        let (now, reads) = clock.get();
        let reads = reads + 1;
        let next = now + TICK * reads;
        clock.set((next, reads));
        next
    })
}

/// Answers every call with status 200 and [`BODY`].
fn answers_200(native: &TestNative) {
    native.answer(CHANNEL, |_, _| Ok(https_reply(200, BODY)));
}

/// Fails every call with code 1, a failure to connect.
fn fails_to_connect(native: &TestNative) {
    native.answer(CHANNEL, |_, _| {
        Err(PluginError::Plugin {
            code: 1,
            message: "a fixed message".to_owned(),
        })
    });
}

fn card_app(
    host: &'static str,
    set_answers: impl FnOnce(&TestNative),
) -> (TestApp, Arc<TestNative>) {
    TestApp::with_native(
        move || column((https_card(host),)).padding(SPACE.l),
        set_answers,
    )
}

/// The runs card alone, on the fake clock and without the wait before a run.
fn runs_app(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>) {
    TestApp::with_native(
        || column((runs_card(HOST, ticking_clock, |_| {}),)).padding(SPACE.l),
        set_answers,
    )
}

/// A wake hook that reports each value sent to the UI thread.
pub(in crate::tests) fn wake_channel(app: &mut TestApp) -> Receiver<()> {
    support::wake_channel(app.app_mut())
}

/// Waits until `read` returns something other than `pending`. The worker may already be done, so it
/// reads before it waits.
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

/// The card's line once the call has ended.
fn card_line_after_send(app: &mut TestApp) -> String {
    let woken = wake_channel(app);
    press_button(app, "Send request");
    wait_until_changed(app, &woken, crate::plugins::WAITING, |app| {
        line_text(app, "HTTPS")
    })
}

/// The text that starts with `https size=<name> `.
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

fn run_and_wait(app: &mut TestApp, size: Size) -> String {
    let woken = wake_channel(app);
    press_button(app, size.button());
    let running = format!("https size={} running", size.name());
    wait_until_changed(app, &woken, &running, |app| run_line(app, size))
}

/// The host and the path are two strings on the wire.
fn asks_for(payload: &[u8], path: &str) -> bool {
    let holds = |part: &str| payload.windows(part.len()).any(|w| w == part.as_bytes());
    holds("localhost") && holds(path)
}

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
        // Reports each wait with the number of clock reads before it.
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
    // Moved into the build, so that only the screen and its run hold the sender.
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
    // The run holds the last sender, so the channel closes when the run ends.
    assert_eq!(
        entered.recv_timeout(HANG_GUARD),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the run ends within the hang guard"
    );
    assert!(plugin_calls(&native).is_empty(), "nothing sent after it");
    app.assert_at_rest();
}

/// The next call that reaches the native side, unanswered. It comes from a pool thread, which wakes
/// nothing, so the test polls.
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
    // The second tap cancels the first run and starts another. Only the first run's end is sent to
    // the UI thread, since the second still waits for its answer.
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
    // The first request's answer comes after its cancel and changes nothing.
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

/// A build that does not allow the measure server: every call is refused with code 6.
fn refuses(native: &TestNative) {
    native.answer(CHANNEL, |_, _| {
        Err(PluginError::Plugin {
            code: 6,
            message: "a fixed message".to_owned(),
        })
    });
}

/// Only the HTTPS channel's calls. The Connectivity card on the page has its own.
fn https_calls(native: &TestNative) -> Vec<PluginCall> {
    plugin_calls(native)
        .into_iter()
        .filter(|call| call.channel == CHANNEL)
        .collect()
}

/// The Plugins page, scrolled to the HTTPS card.
fn plugins_page_at_card(set_answers: impl FnOnce(&TestNative)) -> (Phone, Arc<TestNative>) {
    let mut p = phone();
    let native = TestNative::install_with(&mut p.app, set_answers);
    p.open(PLUGINS);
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

fn page_line_after_send(p: &mut Phone) -> String {
    let woken = support::wake_channel(&mut p.app);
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
