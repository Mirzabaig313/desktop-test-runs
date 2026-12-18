//! The vsync thread over a clock the test drives: the thread is real, its waits are not.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use framebind_host::host::Log;
use framebind_host::testing::{WAIT, heap, lines, recording_log};

use super::*;

/// What a wait of the fake clock does.
enum Step {
    /// Answers this, at this time on the clock.
    Answer(Waited, i64),
    Panic,
}

struct FakeClock {
    steps: Receiver<Step>,
    /// One entry for each wait and each pause.
    calls: Sender<&'static str>,
    /// The test sets the time a wait starts at, and the step the time it ends at.
    now_ns: Arc<AtomicI64>,
}

impl CompositorClock for FakeClock {
    fn wait(&mut self) -> Waited {
        let _ = self.calls.send("wait");
        match self.steps.recv_timeout(WAIT) {
            Ok(Step::Answer(waited, now_ns)) => {
                self.now_ns.store(now_ns, Ordering::SeqCst);
                waited
            }
            Ok(Step::Panic) => panic!("the clock broke"),
            Err(_) => Waited::Failed,
        }
    }

    fn now_ns(&self) -> i64 {
        self.now_ns.load(Ordering::SeqCst)
    }

    fn pause(&mut self) {
        let _ = self.calls.send("pause");
    }
}

/// A source over a fake clock, with the test's ends.
struct Rig {
    source: VsyncSource,
    steps: Sender<Step>,
    calls: Receiver<&'static str>,
    nudges: Receiver<()>,
    lines: Arc<std::sync::Mutex<Vec<String>>>,
    now_ns: Arc<AtomicI64>,
}

impl Rig {
    /// `refused` is how many nudges fail before one goes through.
    fn new(refused: usize) -> Rig {
        let (steps, step) = channel();
        let (call, calls) = channel();
        let (nudge, nudges) = channel();
        let now_ns = Arc::new(AtomicI64::new(0));
        let clock = FakeClock {
            steps: step,
            calls: call,
            now_ns: Arc::clone(&now_ns),
        };
        let (lines, log) = recording_log();
        let log: Log = Arc::new(log);
        let mut refused = refused;
        let source = VsyncSource::start(clock, log, move || {
            if refused > 0 {
                refused -= 1;
                return false;
            }
            nudge.send(()).is_ok()
        });
        Rig {
            source: source.expect("the thread starts"),
            steps,
            calls,
            nudges,
            lines,
            now_ns,
        }
    }

    /// A tick whose wait ends at `now_ns`, the time it started at too.
    fn tick(&self, waited: Waited, now_ns: i64) -> VsyncNews {
        self.waited(waited, now_ns, now_ns)
    }

    /// A tick whose wait starts at `from_ns` and ends at `to_ns`.
    fn waited(&self, waited: Waited, from_ns: i64, to_ns: i64) -> VsyncNews {
        self.now_ns.store(from_ns, Ordering::SeqCst);
        self.source.ask();
        self.steps.send(Step::Answer(waited, to_ns)).expect("sent");
        self.nudged();
        self.source.news()
    }

    fn nudged(&self) {
        self.nudges.recv_timeout(WAIT).expect("the window is told");
    }

    /// Ends the thread, then gives every call it made.
    fn calls_to_the_end(self) -> Vec<&'static str> {
        assert!(self.source.end_within(WAIT), "the thread ended");
        self.calls.try_iter().collect()
    }
}

#[test]
fn each_ask_makes_one_tick() {
    let rig = Rig::new(0);
    for frame in 1..=3 {
        assert_eq!(
            rig.tick(Waited::Ticked, frame * 16_000_000),
            VsyncNews::Tick
        );
        assert_eq!(rig.source.news(), VsyncNews::Nothing, "one tick, read once");
    }
    assert_eq!(rig.calls_to_the_end(), ["wait"; 3]);
}

#[test]
fn an_unasked_source_never_waits() {
    let rig = Rig::new(0);
    assert_eq!(rig.source.news(), VsyncNews::Nothing);
    assert_eq!(rig.calls_to_the_end(), [""; 0]);
}

#[test]
fn an_end_during_a_wait_is_bounded() {
    let rig = Rig::new(0);
    rig.source.ask();
    assert_eq!(rig.calls.recv_timeout(WAIT), Ok("wait"));
    assert!(!rig.source.end_within(Duration::ZERO), "it still waits");
    rig.steps
        .send(Step::Answer(Waited::Ticked, 1))
        .expect("sent");
    assert!(rig.source.end_within(WAIT));
    assert_eq!(rig.source.news(), VsyncNews::Nothing, "no tick at the end");
}

#[test]
fn a_dropped_source_ends_its_thread() {
    let rig = Rig::new(0);
    let Rig { source, calls, .. } = rig;
    drop(source);
    // The clock, and with it the sender, goes with the thread.
    let gone = calls.recv_timeout(WAIT);
    assert_eq!(gone, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
}

#[test]
fn a_failed_wait_is_paced_and_ticks() {
    let rig = Rig::new(0);
    assert_eq!(rig.tick(Waited::Failed, 16_000_000), VsyncNews::Tick);
    assert_eq!(rig.calls_to_the_end(), ["wait", "pause"]);
}

#[test]
fn ticks_that_come_at_once_are_paced() {
    // A wait that begins just before a tick of the compositor is short too: only a second tick
    // right after the first says that the compositor does not pace.
    let rig = Rig::new(0);
    let at_once = 16_000_000 + MIN_TICK_GAP_NS - 1;
    assert_eq!(rig.tick(Waited::Ticked, 16_000_000), VsyncNews::Tick);
    assert_eq!(rig.tick(Waited::Ticked, at_once), VsyncNews::Tick);
    assert_eq!(rig.calls_to_the_end(), ["wait", "wait", "pause"]);
}

#[test]
fn waits_that_return_at_once_are_paced() {
    // A display that is off can answer every wait at once. Frames of 3 ms are more than 1 ms apart,
    // so only the waits' own length shows that nothing paces them.
    let rig = Rig::new(0);
    let frame_ns = 3_000_000;
    let mut at_ns = 0;
    for _ in 0..MAX_SHORT_WAITS + 2 {
        at_ns += frame_ns;
        assert_eq!(rig.waited(Waited::Ticked, at_ns, at_ns), VsyncNews::Tick);
    }
    // A wait of a frame's length starts the count again.
    assert_eq!(
        rig.waited(Waited::Ticked, at_ns + frame_ns, at_ns + 16_000_000),
        VsyncNews::Tick
    );
    at_ns += 16_000_000 + frame_ns;
    assert_eq!(rig.waited(Waited::Ticked, at_ns, at_ns), VsyncNews::Tick);
    let mut expected = vec!["wait"; MAX_SHORT_WAITS as usize - 1];
    expected.extend(["wait", "pause"].repeat(3));
    expected.extend(["wait", "wait"]);
    assert_eq!(rig.calls_to_the_end(), expected);
}

#[test]
fn a_refused_nudge_is_sent_again() {
    let rig = Rig::new(2);
    assert_eq!(rig.tick(Waited::Ticked, 16_000_000), VsyncNews::Tick);
    assert_eq!(rig.calls_to_the_end(), ["wait", "pause", "pause"]);
}

#[test]
fn a_panic_ends_the_thread_and_tells() {
    let rig = Rig::new(0);
    rig.source.ask();
    rig.steps.send(Step::Panic).expect("sent");
    rig.nudged();
    assert_eq!(rig.source.news(), VsyncNews::Ended);
    assert_eq!(lines(&rig.lines), ["panic=vsync"]);
    assert_eq!(rig.calls_to_the_end(), ["wait"]);
}

/// A clock that always ticks, a frame apart.
struct Steady(i64);

impl CompositorClock for Steady {
    fn wait(&mut self) -> Waited {
        self.0 += 16_000_000;
        Waited::Ticked
    }

    fn now_ns(&self) -> i64 {
        self.0
    }

    fn pause(&mut self) {}
}

#[test]
fn a_vsync_tick_makes_no_heap_operation() {
    // Both sides of a tick, on this thread.
    let shared = Shared::default();
    let mut ticker = Ticker {
        clock: Steady(0),
        nudge: || true,
        last_tick_ns: None,
        short_waits: 0,
    };
    let one = |ticker: &mut Ticker<Steady, _>| {
        shared.ask();
        assert!(ticker.turn(&shared));
        assert_eq!(shared.news(), VsyncNews::Tick);
    };
    one(&mut ticker);
    let ops = heap::ops_here(|| (0..100).for_each(|_| one(&mut ticker)));
    assert_eq!(ops, 0);
}

#[test]
fn the_source_falls_back_without_the_clock() {
    assert_eq!(WaitKind::of(true), WaitKind::CompositorClock);
    assert_eq!(WaitKind::of(false), WaitKind::DwmFlush);
    assert_eq!(WaitKind::CompositorClock.limit_line(), None);
    let limit = WaitKind::DwmFlush.limit_line();
    assert_eq!(limit, Some("limit=vsync_dwmflush"));
}

#[test]
fn only_a_tick_of_the_compositor_counts() {
    assert_eq!(compositor_waited(0), Waited::Ticked);
    // A timeout, the display off (STATUS_GRAPHICS_PRESENT_OCCLUDED) and a failure.
    for other in [0x102, 0xC01E_0006, u32::MAX] {
        assert_eq!(compositor_waited(other), Waited::Failed, "{other:#x}");
    }
}

/// The machine's own compositor. A machine with no display may answer at once: the ticks then
/// come paced, so the test holds on each way and prints which one ran.
#[cfg(target_os = "windows")]
#[test]
fn the_machines_vsync_ticks_and_ends() {
    use super::clock::SystemClock;

    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let clock = SystemClock::find(&log);
    let limits = lines(&recorded).len();
    ten_ticks(clock, "found", limits);
}

/// `DwmFlush`, the wait of a Windows without the compositor's clock, on this machine.
#[cfg(target_os = "windows")]
#[test]
fn dwm_flush_ticks_and_ends() {
    ten_ticks(super::clock::SystemClock::dwm_flush(), "dwm_flush", 0);
}

/// Ten ticks of `clock`, asked one at a time, then the thread's end.
#[cfg(target_os = "windows")]
fn ten_ticks(clock: impl CompositorClock, wait: &str, limits: usize) {
    use crate::event_loop::waits::now_ns;

    let quiet: Log = Arc::new(|_: &str| {});
    let (nudge, nudges) = channel();
    let first = now_ns();
    let source = VsyncSource::start(clock, quiet, move || nudge.send(()).is_ok());
    let source = source.unwrap_or_else(|_| panic!("no thread"));
    for tick in 0..10 {
        source.ask();
        let told = nudges.recv_timeout(WAIT);
        assert!(told.is_ok(), "tick {tick}, {limits} limit lines");
        assert_eq!(source.news(), VsyncNews::Tick, "tick {tick}");
    }
    let took_ms = (now_ns() - first) / 1_000_000;
    eprintln!("vsync_wait={wait} vsync_ticks=10 took_ms={took_ms} limit_lines={limits}");
    assert!(nudges.try_recv().is_err(), "a tick nobody asked for");
    assert!(source.end_within(WAIT), "the thread ended");
    // 10 ticks of a 1,000 Hz display, the fastest pace let through, take 9 gaps.
    assert!(took_ms >= 8, "10 ticks in {took_ms} ms");
}
