//! The HTTPS lab screen (`open=https`): the HTTPS card, and timed runs that `scripts/compare.sh`
//! compares with the same runs in the Compose version of this screen.
//!
//! A run sends [`REQUESTS`] `GET`s one after another on a pool thread and times each. Its line
//! starts with `https size=`, and `compare.sh` reads it from the screen. Leaving the screen cancels
//! the run.

use std::rc::Rc;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::CancelToken;
use framebind_core::{Signal, View, signal, warn};
use framebind_widgets::{Look, SPACE, TypeRole, button, card, column, scroll_view, text};

use super::{Calls, Failure, Size, client, get, https_card};
use crate::{card_header, lone_screen};

/// How many requests a run sends.
pub(crate) const REQUESTS: usize = 10;

/// The wait between the tap and the first request, in ms. Press feedback keeps the CPU clock up,
/// and a 1 MiB run is about as short, so it has to end first. `HttpsModel.START_WAIT_MS` in the
/// Compose version and `HTTPS_START_WAIT_S` in `compare.sh` hold the same time.
pub(crate) const START_WAIT_MS: u32 = 1_500;

/// The clock of the runs, which the tests replace.
pub(crate) type Clock = fn() -> Duration;

fn monotonic() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measured {
    body_bytes: usize,
    median_us: u64,
    min_us: u64,
    max_us: u64,
}

pub(crate) fn screen(host: &'static str, look: Look) -> impl View {
    lone_screen(look, move |cx| {
        let page = scroll_view((column((
            text("HTTPS").style(TypeRole::Headline),
            https_card(host),
            runs_card(host, monotonic, thread::sleep),
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),));
        vec![page.build(cx)]
    })
}

/// A button and a line for each reply. `wait` runs on the pool thread before the first request.
pub(crate) fn runs_card(
    host: &'static str,
    clock: Clock,
    wait: impl Fn(Duration) + Clone + Send + 'static,
) -> impl View {
    let [small, large] = Size::ALL.map(|size| run_controls(host, size, clock, wait.clone()));
    card((
        card_header("Runs", "for measuring"),
        small.0,
        small.1,
        large.0,
        large.1,
    ))
    .gap(SPACE.s)
}

fn run_controls(
    host: &'static str,
    size: Size,
    clock: Clock,
    wait: impl Fn(Duration) + Clone + Send + 'static,
) -> (impl View, impl View) {
    let line = signal(format!("https size={} not run", size.name()));
    let calls = Calls::scoped();
    let run = move || start_run(host, size, clock, wait.clone(), &calls, line);
    // No name of its own: `compare.sh` finds the line by its words.
    (button(size.button()).on_tap(run), text(move || line.get()))
}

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
        // A run cancelled during the wait fails at its first `send`.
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

/// The median is the lower of the two middle values.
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

/// Logs the numbers as warnings, the only way for an app to reach the host's log.
fn log_run(m: Measured) {
    warn("HttpsRequests", REQUESTS as u64);
    warn("HttpsBodyBytes", m.body_bytes as u64);
    warn("HttpsMedianUs", m.median_us);
    warn("HttpsMinUs", m.min_us);
    warn("HttpsMaxUs", m.max_us);
}
