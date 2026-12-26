//! The HTTPS lab screen, which the lab property's `open=https` starts on: the HTTPS card and the
//! runs of the plugin's native comparison against the Compose twin's direct
//! `HttpsURLConnection` call (`benchmarks/android-compose`, `--es open https`).
//!
//! A run button waits [`START_WAIT_MS`] on a pool thread, then sends [`REQUESTS`] `GET`s of its
//! reply, one after another on that thread, and times each from the call to the response in
//! hand. The wait lets the press feedback end first, in both apps alike: the twin's button
//! ripple keeps the CPU clock up, and a 1 MiB run is about as short as the ripple. Leaving the
//! screen in the wait cancels the run, which then sends nothing. Its line then reads
//! `https size=<1mib|32mib> requests=<n> body_bytes=<n> median_us=<n> min_us=<n> max_us=<n>`,
//! the line the twin's page shows for the same run and `compare.sh`'s `page:https` reads from a
//! UI dump; a run that fails stops at the first error and reads `https size=<..> failed=<word>`.
//! A finished run also hands its numbers to the host's log as fixed warning kinds, as the Lab
//! page's S6 sequence does (an app has no other way to log). The screen asks for no frame at
//! rest.

use std::rc::Rc;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::CancelToken;
use framebind_core::{BuildCx, Direction, ElementId, LayoutStyle, Signal, View, signal, warn};
use framebind_widgets::{Look, SPACE, TypeRole, button, card, column, scroll_view, set_look, text};

use super::{Calls, Failure, Size, client, get, https_card};
use crate::card_header;

/// How many requests a run sends: section 5 of the plugin's plan asks for 10 of each reply.
pub(crate) const REQUESTS: usize = 10;

/// How long a run waits between its tap and its first timed request, in ms, for both replies.
/// Its twin is `HttpsModel.START_WAIT_MS` in the Compose twin, and `compare.sh`'s
/// `HTTPS_START_WAIT_S` is the same time in seconds.
pub(crate) const START_WAIT_MS: u32 = 1_500;

/// A clock the runs read on their pool thread: production's is monotonic, a test's moves by a
/// fixed step at each read.
pub(crate) type Clock = fn() -> Duration;

/// The time since the first read in this process, from the monotonic clock.
fn monotonic() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// What a finished run measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measured {
    body_bytes: usize,
    median_us: u64,
    min_us: u64,
    max_us: u64,
}

/// The screen: a title, the HTTPS card for `host` and the runs, padded by the safe area, on the
/// monotonic clock.
pub(crate) fn screen(host: &'static str, look: Look) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        set_look(look);
        let safe_area = cx.env().safe_area;
        let root = cx.element();
        crate::bind_fill(cx, root);
        let content = cx.element();
        cx.bind_layout(content, move || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            padding: safe_area.get(),
            ..LayoutStyle::default()
        });
        let page = scroll_view((column((
            text("HTTPS").style(TypeRole::Headline),
            https_card(host),
            runs_card(host, monotonic, thread::sleep),
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),))
        .build(cx);
        cx.set_children(content, &[page]);
        cx.set_children(root, &[content]);
        root
    }
}

/// The runs: one button and one line for each reply, timed on `clock`. `wait` is the wait before
/// a run's first request, called on the pool thread: production's sleeps, a test's does not.
pub(crate) fn runs_card(
    host: &'static str,
    clock: Clock,
    wait: impl Fn(Duration) + Clone + Send + 'static,
) -> impl View {
    let [small, large] = Size::ALL.map(|size| run_controls(host, size, clock, wait.clone()));
    card((
        card_header("Runs", "for compare.sh"),
        small.0,
        small.1,
        large.0,
        large.1,
    ))
    .gap(SPACE.s)
}

/// The button and the line of the runs of `size`.
fn run_controls(
    host: &'static str,
    size: Size,
    clock: Clock,
    wait: impl Fn(Duration) + Clone + Send + 'static,
) -> (impl View, impl View) {
    let line = signal(format!("https size={} not run", size.name()));
    let calls = Calls::scoped();
    let run = move || start_run(host, size, clock, wait.clone(), &calls, line);
    // A plain text: its words are its accessibility label, which a UI dump shows.
    (button(size.button()).on_tap(run), text(move || line.get()))
}

/// Starts a run of `size` on a pool thread; its line shows "running" until the run's value.
fn start_run(
    host: &'static str,
    size: Size,
    clock: Clock,
    wait: impl Fn(Duration) + Send + 'static,
    calls: &Rc<Calls>,
    line: Signal<String>,
) {
    let Some(https) = client(host) else {
        line.set(failed_line(size, "config"));
        return;
    };
    line.set(format!("https size={} running", size.name()));
    let work = move |token: CancelToken| -> Result<Measured, Failure> {
        // A run cancelled in the wait fails at its first `send`, which then sends nothing.
        wait(Duration::from_millis(START_WAIT_MS.into()));
        let mut times_us = Vec::with_capacity(REQUESTS);
        let mut body_bytes = 0;
        for _ in 0..REQUESTS {
            let request = get(host, size);
            let start = clock();
            let response = https.send(request, &token).map_err(Failure::of)?;
            let took = clock().saturating_sub(start);
            body_bytes = response.body().len();
            drop(response);
            times_us.push(u64::try_from(took.as_micros()).unwrap_or(u64::MAX));
        }
        Ok(measure(&mut times_us, body_bytes))
    };
    let done = move |result: Result<Measured, Failure>| match result {
        Ok(measured) => {
            log_run(measured);
            line.set(done_line(size, measured));
        }
        Err(failure) => line.set(failed_line(size, failure.word())),
    };
    if !calls.spawn_newest(work, done) {
        line.set(failed_line(size, "not-started"));
    }
}

/// The median (the lower of the two middle values), the least and the most of `times_us`, which
/// holds [`REQUESTS`] values.
fn measure(times_us: &mut [u64], body_bytes: usize) -> Measured {
    times_us.sort_unstable();
    let middle = times_us.len().saturating_sub(1) / 2;
    Measured {
        body_bytes,
        median_us: times_us.get(middle).copied().unwrap_or(0),
        min_us: times_us.first().copied().unwrap_or(0),
        max_us: times_us.last().copied().unwrap_or(0),
    }
}

fn done_line(size: Size, m: Measured) -> String {
    format!(
        "https size={} requests={REQUESTS} body_bytes={} median_us={} min_us={} max_us={}",
        size.name(),
        m.body_bytes,
        m.median_us,
        m.min_us,
        m.max_us
    )
}

fn failed_line(size: Size, word: &str) -> String {
    format!("https size={} failed={word}", size.name())
}

/// Hands a run's numbers to the host's log: one fixed kind for each, its value as the count.
fn log_run(m: Measured) {
    warn("HttpsRequests", REQUESTS as u64);
    warn("HttpsBodyBytes", m.body_bytes as u64);
    warn("HttpsMedianUs", m.median_us);
    warn("HttpsMinUs", m.min_us);
    warn("HttpsMaxUs", m.max_us);
}
