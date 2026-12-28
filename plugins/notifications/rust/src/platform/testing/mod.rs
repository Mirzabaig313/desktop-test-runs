//! For the tests of a half written in Rust: an engine whose clock only the test moves, a
//! [`LatePost`] of the test's own, and the checks that every half runs over a fake of its system
//! ([`check_random_orders`]). It is
//! [outside the version promise](framebind_core#what-is-promised).
//!
//! A half's own tests hold its surface to each method's docs. The random orders hold the surface
//! and the engine together to what an app relies on: nothing that was posted before a clear or a
//! remove is left, and nothing that was shown after it is taken away.

mod orders;

use std::sync::PoisonError;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

pub use orders::{TestSystem, check_random_orders};

use super::surface::Landing;
use super::{LatePost, NoticeEngine, NoticeSurface, TapSink};

/// Only stops a hang.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// How often [`run_until_idle`] looks.
const LOOK: Duration = Duration::from_micros(100);

/// An engine whose clock stands still until [`pass_time`] moves it. A surface that does not return
/// is given up on once 5 s of that clock passed.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
pub fn engine_with_held_clock<S: NoticeSurface>(
    make_surface: impl FnOnce(TapSink) -> S,
) -> NoticeEngine<S> {
    let engine = NoticeEngine::new(make_surface);
    engine.shared.lock().clock.held = Some(Duration::ZERO);
    engine
}

/// Moves the held clock of `engine` and has every wait look at it. The engine's threads then do
/// what is due; this does not wait for them.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// # Panics
///
/// When the engine was not made with [`engine_with_held_clock`].
pub fn pass_time<S: NoticeSurface>(engine: &NoticeEngine<S>, millis: u32) {
    let mut state = engine.shared.lock();
    let held = state.clock.held.as_mut().expect("a held clock");
    *held += Duration::from_millis(millis.into());
    drop(state);
    engine.shared.changed.notify_all();
}

/// Moves the held clock of `engine`, by `step_ms` at a time, until its threads have nothing left to
/// do: every answer went out, every removal held and no method of the surface runs. `before_step`
/// runs before each step, for a fake system that has a time of its own.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// # Panics
///
/// When it is not idle after 10 s of real time: a removal fails for good, or a method hangs.
pub fn run_until_idle<S: NoticeSurface>(
    engine: &NoticeEngine<S>,
    step_ms: u32,
    before_step: impl FnMut(),
) {
    run_until_idle_beside(engine, step_ms, || false, before_step);
}

/// [`run_until_idle`] that has time pass also while a method of the surface runs and `is_hanging`: it
/// waits for that time.
fn run_until_idle_beside<S: NoticeSurface>(
    engine: &NoticeEngine<S>,
    step_ms: u32,
    is_hanging: impl Fn() -> bool,
    mut before_step: impl FnMut(),
) {
    let start = Instant::now();
    loop {
        let state = engine.shared.lock();
        let is_idle = !state.has_pace_thread && state.jobs.is_empty();
        let is_working = !state.jobs.is_empty();
        drop(state);
        if is_idle {
            return;
        }
        assert!(start.elapsed() < HANG_GUARD, "the engine is never idle");
        std::thread::sleep(LOOK);
        if !is_working || is_hanging() {
            before_step();
            pass_time(engine, step_ms);
        }
    }
}

/// What a call that does not go on waits for.
enum Awaited {
    /// A method of the surface, which runs or hangs.
    Method,
    Time,
}

/// What the call on `caller` waits for; `None` while it, or the pace thread that removes ahead of it,
/// has something to do or has not seen the time that it is.
fn awaited<S: NoticeSurface>(engine: &NoticeEngine<S>, caller: ThreadId) -> Option<Awaited> {
    let state = engine.shared.lock();
    let concerned = 1 + usize::from(state.is_pace_removing);
    if !state.clock.has_waiting(caller) || state.clock.count_waiting() < concerned {
        return None;
    }
    let is_method_awaited = state.jobs.iter().any(|job| !job.is_given_up);
    Some(if is_method_awaited {
        Awaited::Method
    } else {
        Awaited::Time
    })
}

/// What became of a [`LatePost`] that a surface was given.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LateEnd {
    /// The surface said that the post landed.
    Landed,
    /// The value dropped, after `Landed` too.
    Dropped,
}

/// A [`LatePost`] to call a surface's method with, and what becomes of it.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
pub fn late_post() -> (LatePost, Receiver<LateEnd>) {
    let (end_to, ends) = mpsc::channel();
    (LatePost::new(ToldLate(end_to.into())), ends)
}

struct ToldLate(std::sync::Mutex<Sender<LateEnd>>);

impl ToldLate {
    fn tell(&self, end: LateEnd) {
        let to = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // The test can have dropped its end.
        let _ = to.send(end);
    }
}

impl Landing for ToldLate {
    fn landed(&self) {
        self.tell(LateEnd::Landed);
    }
}

impl Drop for ToldLate {
    fn drop(&mut self) {
        self.tell(LateEnd::Dropped);
    }
}
