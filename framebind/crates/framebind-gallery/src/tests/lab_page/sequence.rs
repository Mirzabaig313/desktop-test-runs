//! The S6 sequence on the lab page: 30 turns of S6's ten spinner steps, one step at each of the
//! spinner's own deadlines, and the one line of numbers it keeps when it ends. The reports the
//! host sends are made by the tests, so every number in the line is known.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, BackEvent, BuildCx, ElementId, FrameReport};
use framebind_test::heap;

use super::{assert_at_rest, full_report, lab, leave, line_holding, press, refresh, shows_chooser};
use crate::lab::sequence::{SequenceResult, new_sequence};
use crate::scene_set::SceneId;
use crate::tests::{FRAME_NS, H, Phone, SCALE, W, painter};

/// The lab page's button for the sequence.
const BUTTON: &str = "Run S6 × 30";
/// S6's ten spinner steps, thirty times.
const STEPS: u32 = 300;
/// More vsyncs than the sequence takes: 300 steps of 125 ms are 37.5 s.
const VSYNC_LIMIT: u32 = 2_400;
/// The frames the app draws before the first counted step: the one that builds the scene and
/// starts the sequence, whose first call finds the spinner's grid.
const SETUP_FRAMES: u32 = 1;

/// The numbers the finished run kept, as the line they make, or `None` while it runs.
fn kept(p: &mut Phone) -> Option<String> {
    let lab = p.g.lab;
    let result = p.app.update(|| lab.sequence.get_untracked());
    result.map(|r| r.to_string())
}

/// Taps the button, then draws vsyncs until the run has kept its numbers; how many frames were
/// drawn. `each` runs after each frame drawn, with its number from 1.
fn run_sequence(p: &mut Phone, mut each: impl FnMut(&mut Phone, u32)) -> u32 {
    press(p, BUTTON);
    let mut drawn = 0;
    for _ in 0..VSYNC_LIMIT {
        if p.frame().is_some() {
            drawn += 1;
            each(p, drawn);
        }
        if kept(p).is_some() {
            return drawn;
        }
    }
    panic!("the sequence never ended");
}

/// A report with a GPU time and the pixels a partial redraw covered, `None` for a stage that
/// is off.
fn report(gpu_ns: Option<u64>, damage_pixels: Option<u64>) -> FrameReport {
    let mut r = full_report();
    r.gpu_ns = gpu_ns;
    r.damage_pixels = damage_pixels;
    r
}

/// Sends `reports` one at a time, one every `every` frames drawn from the frame `first`.
fn feed(reports: Vec<FrameReport>, first: u32, every: u32) -> impl FnMut(&mut Phone, u32) {
    move |p, drawn| {
        if drawn < first || !(drawn - first).is_multiple_of(every) {
            return;
        }
        if let Some(r) = reports.get(((drawn - first) / every) as usize) {
            p.app.set_frame_report(*r);
        }
    }
}

/// Nine reports, out of order, with GPU times of 10 to 90 µs and a tenth of that in pixels.
fn nine_reports() -> Vec<FrameReport> {
    [50, 10, 90, 30, 70, 20, 80, 40, 60]
        .into_iter()
        .map(|n| report(Some(n * 1_000), Some(n * 100)))
        .collect()
}

#[test]
fn the_spinner_run_draws_three_hundred_steps() {
    let mut p = lab();
    let drawn = run_sequence(&mut p, feed(nine_reports(), 40, 20));
    // One frame for each step, each at the spinner's own deadline, and the frames before the
    // first step.
    assert_eq!(drawn, SETUP_FRAMES + STEPS, "a frame for each step");
    let kept = kept(&mut p).expect("the run ended");
    assert!(kept.contains(" frames=300 "), "{kept}");
}

#[test]
fn the_spinner_run_rests_afterwards() {
    let mut p = lab();
    run_sequence(&mut p, |_, _| {});
    // The scene's own spinner keeps its timer; the run adds nothing: no frame a vsync later,
    // and a second of vsyncs draws the spinner's 8 steps and no more.
    assert_at_rest(&mut p, "after the run", true);
    let drawn = (0..60).filter(|_| p.frame().is_some()).count();
    assert!(
        (7..=8).contains(&drawn),
        "{drawn} frames in a second: the spinner's steps only"
    );
}

/// An app that holds the sequence's counter and nothing else: no spinner, no scene, so any frame
/// it asks for or deadline it keeps is the counter's.
struct Counter {
    app: App,
    now: i64,
    kept: Rc<Cell<Option<SequenceResult>>>,
}

impl Counter {
    fn new() -> Counter {
        let kept = Rc::new(Cell::new(None));
        let put = Rc::clone(&kept);
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| -> ElementId {
                let env = cx.env();
                // The app takes frame reports only while it shows the statistics line.
                env.show_frame_stats.set(true);
                let report = env.frame_report;
                new_sequence(report, move |r| put.set(Some(r))).start();
                cx.element()
            }
        });
        app.set_viewport(W, H, SCALE);
        Counter { app, now: 0, kept }
    }

    /// One vsync later: whether the frame was drawn, and if so whether it wants another.
    fn frame(&mut self) -> Option<bool> {
        self.now += FRAME_NS;
        self.app.frame(self.now).map(|f| f.wants_next)
    }

    /// Frames until the counter has kept its numbers; the last frame's `wants_next`.
    fn run_to_end(&mut self) -> bool {
        let mut wants_next = true;
        for _ in 0..VSYNC_LIMIT {
            wants_next = self.frame().unwrap_or(wants_next);
            if self.kept.get().is_some() {
                return wants_next;
            }
        }
        panic!("the counter never ended");
    }
}

#[test]
fn the_counter_alone_rests_when_it_ends() {
    let mut c = Counter::new();
    let wants_next = c.run_to_end();
    assert!(!wants_next, "the last step wants no frame");
    assert_eq!(c.app.next_deadline_ns(), None, "no deadline after the run");
    for _ in 0..120 {
        assert_eq!(c.frame(), None, "no frame after the run");
    }
}

#[test]
fn steady_steps_make_no_heap_operations() {
    let mut c = Counter::new();
    // The setup frame and the first step are not steady: the first builds the app, and the
    // first call finds the grid. Every step after them up to the 289th is counted, each with a
    // report that differs from the last, so each takes a sample and the list of samples fills
    // past every size a growing list would pass.
    let (first_counted, last_counted) = (SETUP_FRAMES + 1, 290);
    let mut drawn = 0;
    for n in 1..=VSYNC_LIMIT {
        c.app
            .set_frame_report(report(Some(u64::from(n) * 1_000), Some(u64::from(n))));
        let (frame, ops) = heap::count(|| c.frame());
        if drawn >= first_counted {
            assert_eq!(ops, 0, "heap operations in vsync {n}");
        }
        drawn += u32::from(frame.is_some());
        if drawn == last_counted {
            break;
        }
    }
    assert_eq!(drawn, last_counted, "the steps came");
    assert!(c.kept.get().is_none(), "the run is going");
}

#[test]
fn the_line_has_fixed_keys_and_numbers_only() {
    let mut p = lab();
    run_sequence(&mut p, feed(nine_reports(), 40, 20));
    // The median and the 90th percentile of the nine GPU times, and the nine damages added.
    let expected =
        "sequence scene=6 frames=300 gpu_median_ns=50000 p90_ns=90000 damage_pixels=45000";
    assert_eq!(kept(&mut p).as_deref(), Some(expected));
    // The page keeps it, where a person reads it after Back.
    leave(&mut p, SceneId::SmallChange, 0);
    assert_eq!(
        line_holding(&super::tree(&mut p.app), "sequence scene=6"),
        expected
    );
}

#[test]
fn a_few_reports_give_nearest_rank_numbers() {
    let mut p = lab();
    let four = [40, 10, 30, 20]
        .into_iter()
        .map(|n| report(Some(n * 1_000), Some(n)))
        .collect();
    run_sequence(&mut p, feed(four, 40, 20));
    assert_eq!(
        kept(&mut p).as_deref(),
        Some("sequence scene=6 frames=300 gpu_median_ns=20000 p90_ns=40000 damage_pixels=100")
    );
}

#[test]
fn damage_pixels_is_zero_with_the_stage_off() {
    let mut p = lab();
    let off = (1..=3).map(|n| report(Some(n * 1_000), None)).collect();
    run_sequence(&mut p, feed(off, 40, 20));
    assert_eq!(
        kept(&mut p).as_deref(),
        Some("sequence scene=6 frames=300 gpu_median_ns=2000 p90_ns=3000 damage_pixels=0")
    );
}

#[test]
fn reports_without_gpu_times_leave_dashes() {
    let mut p = lab();
    let none = (1..=3).map(|n| report(None, Some(n * 10))).collect();
    run_sequence(&mut p, feed(none, 40, 20));
    assert_eq!(
        kept(&mut p).as_deref(),
        Some("sequence scene=6 frames=300 gpu_median_ns=-- p90_ns=-- damage_pixels=60")
    );
}

#[test]
fn a_run_with_no_report_has_dashes() {
    let mut p = lab();
    run_sequence(&mut p, |_, _| {});
    assert_eq!(
        kept(&mut p).as_deref(),
        Some("sequence scene=6 frames=300 gpu_median_ns=-- p90_ns=-- damage_pixels=0")
    );
}

#[test]
fn reports_before_the_lag_are_not_samples() {
    // A report sent before the run, and one sent in each of its first frames, cover frames of
    // the page before the run: only a report seen after the second step counts. A report sent
    // after frame `d` is seen at step `d`, so those of frames 3 to 12 count. The frame numbers
    // are fixed: they pin the lag at 2 steps.
    let mut p = lab();
    p.app.set_frame_report(report(Some(9_000), Some(9)));
    let early: Vec<FrameReport> = (1..=12).map(|n| report(Some(n * 1_000), Some(n))).collect();
    run_sequence(&mut p, feed(early, 1, 1));
    assert_eq!(
        kept(&mut p).as_deref(),
        Some("sequence scene=6 frames=300 gpu_median_ns=7000 p90_ns=11000 damage_pixels=75")
    );
}

#[test]
fn the_sequence_runs_the_scene_it_names() {
    // The line says scene 6 and 300 frames: S6 and ten spinner steps, thirty times.
    let name = SceneId::SmallChange.name();
    assert!(name.starts_with("S6 "), "{name}");
    let steps = SceneId::SmallChange
        .frames()
        .iter()
        .filter(|f| f.name.starts_with("step "))
        .count();
    assert_eq!(steps, 10);
    assert_eq!(steps as u32 * 30, STEPS);
}

#[test]
fn the_numbers_reach_the_host_log() {
    let mut p = lab();
    run_sequence(&mut p, feed(nine_reports(), 40, 20));
    let logged: Vec<(&str, u64)> = p
        .app
        .take_warnings()
        .iter()
        .filter(|w| w.kind.starts_with("Sequence"))
        .map(|w| (w.kind, w.count))
        .collect();
    assert_eq!(
        logged,
        [
            ("SequenceFrames", 300),
            ("SequenceGpuMedianNs", 50_000),
            ("SequenceGpuP90Ns", 90_000),
            ("SequenceDamagePixels", 45_000),
        ]
    );
}

#[test]
fn leaving_mid_sequence_keeps_and_logs_nothing() {
    let mut p = lab();
    press(&mut p, BUTTON);
    for _ in 0..200 {
        p.frame();
    }
    assert!(kept(&mut p).is_none(), "the run is going");
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    refresh(&mut p);
    assert!(shows_chooser(&mut p));
    assert!(kept(&mut p).is_none());
    assert!(
        !super::holding(&super::tree(&mut p.app), "No sequence yet").is_empty(),
        "the page says no run has ended"
    );
    assert!(
        p.app
            .take_warnings()
            .iter()
            .all(|w| !w.kind.starts_with("Sequence")),
        "nothing logged"
    );
    assert_at_rest(&mut p, "after leaving mid-run", false);
    // A vsync-paced frame is never drawn for the run once it is gone.
    p.now += 60 * FRAME_NS;
    assert!(p.app.frame(p.now).is_none());
}

#[test]
fn the_sequence_button_is_named_and_big_enough() {
    let mut p = lab();
    let u = super::tree(&mut p.app);
    let id = super::one(&u, super::Role::Button, BUTTON);
    let (_, node) = u.nodes.iter().find(|(i, _)| *i == id).expect("node");
    let b = node.bounds().expect("bounds");
    // 44 dp drawn (the control height), 48 dp tapped through the hit outset.
    assert!(b.width() >= 47.99 && b.height() >= 43.99, "{b:?} dp");
}
