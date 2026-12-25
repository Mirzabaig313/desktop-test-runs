//! The frame report between the render thread and the app: when the host writes it, what it
//! logs beside the `frames=` line, and what it costs.

use super::*;
use crate::testing::{heap, sample_report};
use framebind_core::{Dimension, Env, LayoutStyle};
use framebind_render::report::FrameReport;

/// A host over a fake backend. Its root is one element, which reads `Env::frame_report` in a
/// binding when `reading` (so a write to it changes the layout and wants a frame, as a footer
/// that shows the report would) and reads nothing otherwise; the test reads the signal itself.
struct Watched {
    host: TestHost,
    probe: Probe,
    log_lines: Arc<Mutex<Vec<String>>>,
    env: Env,
    /// The time of the last frame [`Watched::step`] drew.
    now_ns: i64,
}

impl Watched {
    /// The app shows statistics when `show`; the backend gives a report when `report`. The
    /// backend hands each `Drawn` over after it published the frame's report, so a test that
    /// has received frame `n`'s draw knows that report is there.
    fn new(show: bool, report: bool, reading: bool) -> Watched {
        Watched::with_report(show, report.then(sample_report), reading)
    }

    /// As [`Watched::new`], with the report the backend gives (`None`: it gives none).
    fn with_report(show: bool, report: Option<FrameReport>, reading: bool) -> Watched {
        let (mut host, log_lines) = host_with(gallery());
        // The `frames=` lines are on by default only in a debug build; these tests read them in
        // every profile.
        host.set_frame_stats_logged(true);
        assert!(host.config(DENSITY, 1.0, 0, false));
        let (mut fake, probe) = FakeBackend::new();
        fake.recycles = true;
        fake.report = report;
        host.attach(Box::new(fake), SIZE);
        let made: Rc<Cell<Option<Env>>> = Rc::default();
        let m = Rc::clone(&made);
        let painter = TextPainter::with_collection(FontCollection::single(font()));
        host.core.app = App::new(painter, move || {
            move |cx: &mut BuildCx| {
                let env = cx.env();
                m.set(Some(env));
                let root = cx.element();
                if reading {
                    // The width follows the report, so a write changes the layout.
                    cx.bind_layout(root, move || LayoutStyle {
                        width: Dimension::Dp(
                            env.frame_report
                                .with(|r| r.map_or(10.0, |r| 10.0 + (r.render_ns % 4096) as f32)),
                        ),
                        ..LayoutStyle::default()
                    });
                }
                root
            }
        });
        host.core.apply_viewport();
        host.core.apply_insets();
        let env = made.get().expect("built");
        host.core.app.update(|| env.show_frame_stats.set(show));
        Watched {
            host,
            probe,
            log_lines,
            env,
            now_ns: 0,
        }
    }

    /// The next frame at the deadline the host reports (one frame on when it reports none),
    /// drawn, as the Choreographer would wake it. Returns its time.
    fn step(&mut self) -> i64 {
        let wanted = self.host.next_deadline_ns();
        self.now_ns = wanted
            .unwrap_or(self.now_ns + FRAME_NS)
            .max(self.now_ns + 1);
        self.host.frame(self.now_ns);
        self.probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        self.now_ns
    }

    /// What the app holds as the report now.
    fn shown(&mut self) -> Option<FrameReport> {
        let env = self.env;
        self.host
            .core
            .app
            .update(|| env.frame_report.get_untracked())
    }

    /// The on-screen statistics line the app holds now.
    fn line(&mut self) -> String {
        let env = self.env;
        self.host
            .core
            .app
            .update(|| env.frame_stats.get_untracked())
    }

    /// Frame `n`, drawn.
    fn draw(&mut self, n: i64) -> bool {
        draw(&mut self.host, &self.probe, n).0
    }

    /// Frames `1..=last` of a running animation; the frame numbers after which the app held a
    /// report it did not hold before.
    fn frames_that_wrote(&mut self, last: i64) -> Vec<i64> {
        let mut written = Vec::new();
        let mut known = self.shown();
        for n in 1..=last {
            self.draw(n);
            let now = self.shown();
            if now != known {
                written.push(n);
            }
            known = now;
        }
        written
    }
}

/// A watched host that has drawn frame 0 and runs an animation, so every frame wants the next.
fn running(show: bool, report: bool, reading: bool) -> (Watched, framebind_core::Ticker) {
    let mut w = Watched::new(show, report, reading);
    w.draw(0);
    let ticker = animate(&mut w.host);
    (w, ticker)
}

#[test]
fn reports_reach_the_app_once_a_second() {
    let (mut w, _ticker) = running(true, true, false);
    let written = w.frames_that_wrote(130);
    // Frame 1 follows a frame that wanted none (the animation started after it), so the first
    // report shows with frame 2, the first frame that is due.
    assert_eq!(written.first(), Some(&2), "{written:?}");
    assert!(written.len() >= 2, "a report every second: {written:?}");
    for pair in written.windows(2) {
        assert!(
            pair[1] - pair[0] >= 60,
            "at most once per second: {written:?}"
        );
    }
}

/// The footer's third number is the report's GPU time, the second the render thread's CPU time
/// (7 µs in the fake's draw, whatever the report says).
#[test]
fn the_footer_line_shows_the_reported_gpu_time() {
    let mut report = sample_report();
    report.gpu_ns = Some(2_340_000);
    // A footer that took its render time from the report would read 5.67 ms.
    report.render_ns = 5_670_000;
    let mut w = Watched::with_report(true, Some(report), false);
    w.draw(0);
    let _ticker = animate(&mut w.host);
    w.frames_that_wrote(130);
    let line = w.line();
    assert!(line.starts_with("ui "), "{line}");
    assert!(
        line.ends_with(" ms · render 0.01 ms · gpu 2.34 ms"),
        "{line}"
    );
}

/// An app whose backend makes no report still gets a footer: the render time, and `--` for
/// the GPU.
#[test]
fn without_a_report_the_footer_has_no_gpu_time() {
    let (mut w, _ticker) = running(true, false, false);
    w.frames_that_wrote(130);
    let line = w.line();
    assert!(line.ends_with(" ms · render 0.01 ms · gpu -- ms"), "{line}");
}

/// A statistics step reads the published report once (one lock): the line's GPU time and the
/// report the app holds are the same publish. The `frames=` log is off, so its own read of the
/// report is not in the count.
#[test]
fn a_statistics_step_reads_the_report_once() {
    use crate::render_thread::REPORT_READS;
    let (mut w, _ticker) = running(true, true, false);
    w.host.set_frame_stats_logged(false);
    let mut reads_in_total = 0;
    for n in 1..=200 {
        let before = REPORT_READS.with(Cell::get);
        w.draw(n);
        let reads = REPORT_READS.with(Cell::get) - before;
        assert!(reads <= 1, "frame {n} read the report {reads} times");
        reads_in_total += reads;
    }
    assert!(reads_in_total >= 2, "{reads_in_total} statistics steps ran");
}

#[test]
fn a_report_alone_wants_no_frame() {
    // The frame of the second write, found in a run of its own.
    let write_frame = {
        let (mut w, _ticker) = running(true, true, true);
        w.frames_that_wrote(130)[1]
    };
    // The animation stops just before it, so that frame is the last one anything else wants:
    // its write changes what the app reads, and must ask for nothing more.
    let (mut w, ticker) = running(true, true, true);
    for n in 1..write_frame {
        w.draw(n);
    }
    let before = w.shown();
    w.host.core.app.update(|| ticker.stop());
    assert!(!w.draw(write_frame), "the write frame wants no next frame");
    assert_ne!(w.shown(), before, "the report was written in it");
    for n in write_frame + 1..=write_frame + 300 {
        assert!(!w.host.frame(n * FRAME_NS), "frame {n}");
    }
    assert!(w.probe.drawn.try_recv().is_err(), "nothing was drawn");
    assert_eq!(w.host.next_deadline_ns(), None, "no timer either");
}

#[test]
fn no_frame_at_rest_with_the_report_on() {
    let mut w = Watched::new(true, true, true);
    assert!(!w.draw(0), "nothing wants a second frame");
    assert!(
        w.host
            .core
            .render
            .as_ref()
            .and_then(RenderThread::last_frame_report)
            .is_some(),
        "a report is waiting on the render thread"
    );
    for n in 1..=300 {
        assert!(!w.host.frame(n * FRAME_NS), "frame {n}");
    }
    assert!(w.probe.drawn.try_recv().is_err(), "nothing was drawn");
    assert_eq!(w.host.next_deadline_ns(), None, "no timer either");
    assert_eq!(w.shown(), None, "and no report was written");
}

#[test]
fn no_report_is_written_while_stats_hidden() {
    let (mut w, _ticker) = running(false, true, false);
    assert!(w.frames_that_wrote(130).is_empty());
    assert_eq!(w.shown(), None);
    let logged = lines(&w.log_lines);
    assert!(
        logged.iter().any(|l| l.starts_with("report ")),
        "the log line does not need the overlay: {logged:?}"
    );
}

/// The keys of a `key=value` line, in order.
fn keys_of(line: &str) -> Vec<&str> {
    line.split(' ')
        .map(|t| t.split_once('=').expect("key=value").0)
        .collect()
}

#[test]
fn the_report_line_follows_the_frames_line() {
    let (mut w, _ticker) = running(true, true, false);
    for n in 1..=61 {
        w.draw(n);
    }
    let logged = lines(&w.log_lines);
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert!(logged[0].starts_with("frames="), "{}", logged[0]);
    let rest = logged[1].strip_prefix("report ").expect("a report line");
    assert_eq!(keys_of(rest), keys_of(&sample_report().to_string()));
    assert!(rest.contains(" gpu_ns=5000 "), "{rest}");
}

#[test]
fn the_ui_time_is_the_previous_frames() {
    const HOUR_NS: u64 = 3_600_000_000_000;
    let (mut w, _ticker) = running(true, true, false);
    // Before each frame the previous frame's UI time is set to an hour, a value no real frame
    // has, so neither the written report nor the logged one can pick up the current frame's
    // time (which the host sets only at the end of the frame) by chance.
    let mut written = None;
    for n in 1..=70 {
        w.host.core.last_ui = Some(Duration::from_secs(3600));
        w.draw(n);
        written = written.or_else(|| w.shown());
    }
    assert_eq!(written.expect("a report was written").ui_ns, HOUR_NS);
    let logged = lines(&w.log_lines);
    let report = logged
        .iter()
        .find(|l| l.starts_with("report "))
        .expect("a report line");
    assert!(
        report.starts_with("report ui_ns=3600000000000 "),
        "{report}"
    );
}

#[test]
fn the_frames_line_is_unchanged() {
    for report in [false, true] {
        let (mut w, _ticker) = running(true, report, false);
        for n in 1..=61 {
            w.draw(n);
        }
        let logged = lines(&w.log_lines);
        let first = &logged[0];
        assert!(first.starts_with("frames="), "{first}");
        assert_eq!(
            keys_of(first),
            [
                "frames",
                "ui_avg_us",
                "ui_p99_us",
                "render_avg_us",
                "render_p99_us",
                "atlas"
            ]
        );
        assert!(
            first.ends_with(" render_avg_us=7 render_p99_us=7 atlas=1024"),
            "{first}"
        );
        assert_eq!(logged.len(), 1 + usize::from(report), "{logged:?}");
    }
}

/// What one counted frame did.
struct CountedFrame {
    /// The UI thread's heap operations in `HostCore::frame`.
    ops: u64,
    /// The app held a report it did not hold before.
    report_written: bool,
    /// The statistics line's text changed (it shows the real clock's microseconds, so whether
    /// it changed from one second to the next is not the test's to choose).
    line_changed: bool,
}

/// Frames `71..=200` of a running animation with the statistics shown and the `frames=` log
/// off, counted. The first 70 frames warm the statistics window and the first writes.
fn counted_frames(report: bool) -> Vec<CountedFrame> {
    let (mut w, _ticker) = running(true, report, false);
    w.host.set_frame_stats_logged(false);
    for n in 1..=70 {
        w.draw(n);
    }
    let env = w.env;
    let line = |w: &mut Watched| w.host.core.app.update(|| env.frame_stats.get_untracked());
    let (mut report_known, mut line_known) = (w.shown(), line(&mut w));
    let mut frames = Vec::new();
    for n in 71..=200 {
        let host = &mut w.host;
        let ops = heap::ops_here(|| {
            host.frame(n * FRAME_NS);
        });
        w.probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        let (report_now, line_now) = (w.shown(), line(&mut w));
        frames.push(CountedFrame {
            ops,
            report_written: report_now != report_known,
            line_changed: line_now != line_known,
        });
        (report_known, line_known) = (report_now, line_now);
    }
    frames
}

/// The report step of a statistics step: the read of the latest report and its write to the
/// app (`HostCore::latest_report`, `HostCore::write_report_to_app`).
fn report_step(host: &mut TestHost) {
    let report = host.core.latest_report();
    host.core.write_report_to_app(report);
}

/// What the report step of a frame (`HostCore::write_report_to_app`) costs on the UI thread when
/// the report differs from the one the app holds: none, as the signal's write reuses its box
/// (2 before 2026-12-18).
const REPORT_WRITE_HEAP_OPS: u64 = 0;

/// What the statistics line costs in the frame that writes it, when its text is the same as
/// before (the string is made and dropped; see `the_stats_line_is_one_allocation`) and when
/// it changed (the string is made and kept, and the old one's text freed: the signal's write
/// reuses its box; 4 before 2026-12-18).
const STATS_LINE_SAME_HEAP_OPS: u64 = 2;
const STATS_LINE_CHANGED_HEAP_OPS: u64 = 2;

fn line_heap_ops(frame: &CountedFrame) -> u64 {
    if frame.line_changed {
        STATS_LINE_CHANGED_HEAP_OPS
    } else {
        STATS_LINE_SAME_HEAP_OPS
    }
}

#[test]
fn the_report_write_costs_exact_heap_operations() {
    // The step on its own.
    let (mut w, _ticker) = running(true, true, false);
    for n in 1..=5 {
        // Another frame, so the render thread's report differs from the one written before.
        w.draw(n);
        let host = &mut w.host;
        let ops = heap::ops_here(|| report_step(host));
        assert_eq!(ops, REPORT_WRITE_HEAP_OPS, "write {n}");
    }
    // The same step with nothing new to write only compares.
    let host = &mut w.host;
    assert_eq!(heap::ops_here(|| report_step(host)), 0);
    // Whole frames, with the report on and off. A frame between the writes touches no heap.
    // The frame that writes costs the statistics line's operations, and with the report on
    // the step's two more.
    let off = counted_frames(false);
    let on = counted_frames(true);
    let mut between = 0;
    let mut writes = 0;
    for (i, (with, without)) in on.iter().zip(&off).enumerate() {
        let n = 71 + i as i64;
        if with.report_written {
            writes += 1;
            assert_eq!(
                with.ops,
                line_heap_ops(with) + REPORT_WRITE_HEAP_OPS,
                "write frame {n}, report on"
            );
            assert_eq!(
                without.ops,
                line_heap_ops(without),
                "write frame {n}, report off"
            );
        } else {
            assert_eq!((with.ops, without.ops), (0, 0), "frame {n}");
            between += 1;
        }
    }
    assert!(writes >= 2, "{writes} writes in the frames");
    assert!(between >= 120, "{between} frames between writes compared");
}

// ---- an app paced by its own deadline (a spinner, a caret blink) ----

/// Starts a ticker that sleeps 125 ms after each call, as a spinner's does, so every frame it
/// draws wants no next frame and the host wakes it at the app's deadline. It stops itself after
/// `calls` calls.
fn pace(host: &mut TestHost, calls: u32) -> framebind_core::Ticker {
    pace_every(host, calls, 125.0)
}

/// As [`pace`], with a sleep of `sleep_ms` after each call.
fn pace_every(host: &mut TestHost, calls: u32, sleep_ms: f32) -> framebind_core::Ticker {
    host.core.app.update(|| {
        let slot: Rc<Cell<Option<framebind_core::Ticker>>> = Rc::default();
        let own = Rc::clone(&slot);
        let mut made = 0;
        let ticker = framebind_core::ticker(move |_| {
            made += 1;
            if let Some(t) = own.get() {
                t.sleep(sleep_ms);
            }
            made < calls
        });
        slot.set(Some(ticker));
        ticker.start();
        ticker
    })
}

/// The `frames=` lines in `log`.
fn frames_lines(log: &Mutex<Vec<String>>) -> Vec<String> {
    let all = lines(log);
    all.into_iter()
        .filter(|l| l.starts_with("frames="))
        .collect()
}

#[test]
fn a_paced_app_gets_a_report_a_second() {
    let mut w = Watched::new(true, true, false);
    w.draw(0);
    let _ticker = pace(&mut w.host, u32::MAX);
    let mut known = w.shown();
    let mut written = Vec::new();
    // Five seconds of 125 ms steps.
    for _ in 0..40 {
        let at = w.step();
        let now = w.shown();
        if now != known {
            written.push(at);
        }
        known = now;
    }
    assert!(written.len() >= 4, "a report every second: {written:?}");
    for pair in written.windows(2) {
        assert!(pair[1] - pair[0] >= 1_000_000_000, "{written:?}");
    }
    let line = w.line();
    assert!(
        line.starts_with("ui ") && line.contains(" gpu 0.01 ms"),
        "{line}"
    );
}

#[test]
fn a_paced_app_logs_a_line_a_second() {
    let mut w = Watched::new(false, true, false);
    w.draw(0);
    let _ticker = pace(&mut w.host, u32::MAX);
    for _ in 0..40 {
        w.step();
    }
    let frames = frames_lines(&w.log_lines);
    assert!((4..=5).contains(&frames.len()), "{frames:?}");
    // The first window counts the frame that opened it too.
    for (i, line) in frames.iter().enumerate() {
        let steps = if i == 0 { "frames=9 " } else { "frames=8 " };
        assert!(line.starts_with(steps), "a window of a second: {line}");
    }
    let reports = lines(&w.log_lines)
        .iter()
        .filter(|l| l.starts_with("report "))
        .count();
    assert_eq!(reports, frames.len(), "a report line with each");
}

/// A frame that comes before the deadline draws nothing, so the statistics, due or not, do
/// not give it something to draw.
#[test]
fn an_early_frame_writes_no_statistics() {
    let mut w = Watched::new(true, true, false);
    w.draw(0);
    // Steps of 300 ms do not line up with the second: the step after a write is due a
    // second on only at the one after.
    let _ticker = pace_every(&mut w.host, u32::MAX, 300.0);
    let mut written_at = None;
    // The first call, which puts the ticker to sleep.
    w.step();
    let mut known = w.shown();
    let deadline = loop {
        let deadline = w.host.next_deadline_ns().expect("the ticker sleeps");
        if written_at.is_some_and(|t| deadline - 1_000_000 - t >= 1_000_000_000) {
            break deadline;
        }
        let at = w.step();
        let now = w.shown();
        if now != known {
            written_at = Some(at);
        }
        known = now;
        assert!(at < 20_000_000_000, "a statistics step was never due");
    };
    // A statistics step is due a millisecond before the deadline, a second after the last.
    let (line, report) = (w.line(), w.shown());
    assert!(!w.host.frame(deadline - 1_000_000), "no frame is wanted");
    assert!(w.probe.drawn.try_recv().is_err(), "nothing was drawn");
    assert_eq!((w.line(), w.shown()), (line, report), "nothing was written");
    assert_eq!(
        w.host.next_deadline_ns(),
        Some(deadline),
        "the deadline stays"
    );
}

/// An app that ends its own animation is at rest: its statistics window ends with it, so the
/// next animation, long after, logs its own first second and not a line over the gap.
#[test]
fn a_resting_app_starts_a_new_statistics_window() {
    let mut w = Watched::new(false, false, false);
    w.draw(0);
    let _first = pace(&mut w.host, 4);
    for _ in 0..3 {
        w.step();
    }
    // The fourth call ends the ticker: its frame draws nothing.
    let last = w.host.next_deadline_ns().expect("the ticker sleeps");
    assert!(!w.host.frame(last));
    assert_eq!(w.host.next_deadline_ns(), None, "the ticker ended");
    w.now_ns = last;
    assert!(frames_lines(&w.log_lines).is_empty(), "under a second");
    // Five seconds on: a jump of over 10 s would reset the app's clock.
    w.now_ns += 5_000_000_000;
    let _second = pace(&mut w.host, u32::MAX);
    // Eight frames reach 875 ms past the first one.
    for _ in 0..8 {
        w.step();
    }
    assert!(
        frames_lines(&w.log_lines).is_empty(),
        "a window from the restart"
    );
    w.step();
    assert_eq!(frames_lines(&w.log_lines).len(), 1, "the second second");
}

/// A timer that changes nothing draws no frame on its own, so a statistics line that is due
/// at its wake does not give it something to draw.
#[test]
fn a_timer_wake_draws_nothing_for_the_line() {
    // The root reads the report, so a write to it would change the layout and cause a draw.
    let mut w = Watched::new(false, true, true);
    w.draw(0);
    w.host.core.app.update(|| {
        framebind_core::after(1_000.0, || {});
    });
    // The first frame after the timer counts its delay from.
    w.host.frame(FRAME_NS);
    while w.probe.drawn.try_recv().is_ok() {}
    let wake = w.host.next_deadline_ns().expect("the timer is pending");
    // Shown from here on, with nothing written before, so the line is due at the wake.
    let env = w.env;
    w.host.core.app.update(|| env.show_frame_stats.set(true));
    assert!(!w.host.frame(wake), "the timer changed nothing");
    assert_eq!(w.shown(), None, "nothing was written");
    // The render thread answers in order: when a frame forced after the wake is in, the
    // wake's own draw, had there been one, is in too.
    w.host.core.app.repaint_all();
    w.host.frame(wake + FRAME_NS);
    w.probe.drawn.recv_timeout(WAIT).expect("the forced frame");
    assert!(w.probe.drawn.try_recv().is_err(), "the wake drew nothing");
    assert_eq!(w.host.next_deadline_ns(), None, "the timer fired");
}

/// An app whose next deadline is a second or more away is at rest: the frame after the gap
/// starts a new window and does not log a line over it.
#[test]
fn a_far_deadline_ends_the_statistics_window() {
    let mut w = Watched::new(false, false, false);
    w.draw(0);
    w.host.core.app.update(|| {
        framebind_core::after(5_000.0, || {});
    });
    w.host.core.app.repaint_all();
    w.step();
    assert_eq!(w.host.next_deadline_ns(), Some(w.now_ns + 5_000_000_000));
    w.host.core.app.repaint_all();
    w.now_ns += 3_000_000_000;
    w.host.frame(w.now_ns);
    w.probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    assert!(
        frames_lines(&w.log_lines).is_empty(),
        "a window over the gap: {:?}",
        frames_lines(&w.log_lines)
    );
}
