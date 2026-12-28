//! The Lab page: shows any frame of the renderer's scene set on the whole surface and reports what
//! it cost.
//!
//! A shown frame replaces the gallery's shell with the scene's root ([`surface`]), so the picture
//! is the one the scene tests draw. It applies the scene's steps up to that frame, runs
//! [`RUN_FRAMES`] frames, and keeps the first frame report written after them. Steps that belong to
//! the host (font scale, a held back, time) are left out, and the page names each frame that lacks
//! one. S1 is the List page itself, inside the shell.
//!
//! "Run S6 × 30" counts the steps of S6's spinner to measure partial redraw ([`sequence`]).

use framebind_core::{
    BackEvent, BuildCx, Edges, ElementId, FrameReport, LayoutStyle, Signal, Ticker, View, after,
    on_cleanup, signal, ticker,
};
use framebind_widgets::{ColorRole, Look, SPACE, TypeRole, text};

use crate::scene_set::{Calibration, Controls, SceneId, Step, Timer, view};
use crate::tab_form::{Navigation, Tab};
use crate::{Gallery, Page, hide_from_readers, list};

pub(crate) mod glass;
mod look;
mod page;
pub(crate) mod sequence;

pub(crate) use page::{pushed, screen};

pub(crate) use look::LookSwitch;
use sequence::{SEQUENCE_STEPS, SEQUENCE_TURNS, SequenceResult, log_result, new_sequence};

/// How many frames a run draws.
pub(crate) const RUN_FRAMES: u32 = 20;
/// How many frames `open=glass_weight` draws: at least five seconds at 120 Hz, so several reports
/// arrive.
pub(crate) const GLASS_WEIGHT_FRAMES: u32 = 600;
/// How long a run waits for a report after its last frame, in ms. The host writes at most one a
/// second.
pub(crate) const REPORT_WAIT_MS: u32 = 1_500;
/// A report counts only this many frames after the run's last: that frame has to draw, and the
/// render thread may still be recording another.
pub(crate) const REPORT_LAG_FRAMES: u32 = 2;

/// A frame of a scene, and how to run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    scene: SceneId,
    frame: usize,
    /// Runs S6 as a sequence of spinner steps, not as single frames.
    sequence: bool,
    /// Whether the scene's own buttons work. Only the starts with `open=` set it.
    interactive: bool,
    /// S3's dialog moves as the island (`open=s9`).
    island: bool,
    /// S7's navigator draws its dim as a black layer over the page below (`open=s7,dim=blend`).
    blended_dim: bool,
    run_frames: u32,
}

impl Choice {
    /// The frame as the Lab page shows it.
    pub(crate) fn of(scene: SceneId, frame: usize) -> Choice {
        Choice {
            scene,
            frame,
            sequence: false,
            interactive: false,
            island: false,
            blended_dim: false,
            run_frames: RUN_FRAMES,
        }
    }

    /// `open=glass_weight`: the glass calibration scene for [`GLASS_WEIGHT_FRAMES`] frames.
    pub(crate) fn glass_weight() -> Choice {
        Choice {
            run_frames: GLASS_WEIGHT_FRAMES,
            ..Choice::of(SceneId::Calibration(Calibration::Glass), 0)
        }
    }

    /// S6 at rest, with its spinner's steps counted.
    fn s6_sequence() -> Choice {
        Choice {
            sequence: true,
            ..Choice::of(SceneId::SmallChange, 0)
        }
    }

    /// The frame "S6 Small change: at rest".
    pub(crate) fn s6_at_rest() -> Choice {
        Choice::of(SceneId::SmallChange, 0)
    }

    /// The frame "S2 Card feed: top".
    pub(crate) fn s2_top() -> Choice {
        Choice::of(SceneId::CardFeed, 0)
    }

    /// The frame "S3 Stacked sheets: sheet". "Done" opens the dialog and "Close" closes it.
    pub(crate) fn s3_sheet() -> Choice {
        Choice {
            interactive: true,
            ..Choice::of(SceneId::StackedSheets, 1)
        }
    }

    /// `open=s9`: [`s3_sheet`](Self::s3_sheet) with the dialog in the island motion.
    pub(crate) fn s9_sheet() -> Choice {
        Choice {
            island: true,
            ..Choice::s3_sheet()
        }
    }

    /// The frame "S7 Transition: feed". Each card's "Open" pushes the text page.
    pub(crate) fn s7_feed() -> Choice {
        Choice {
            interactive: true,
            ..Choice::of(SceneId::Transition, 0)
        }
    }

    /// `open=s7,dim=blend`: [`s7_feed`](Self::s7_feed) with a blended dim.
    pub(crate) fn s7_feed_blended_dim() -> Choice {
        Choice {
            blended_dim: true,
            ..Choice::s7_feed()
        }
    }
}

/// A finished run, with the report that arrived after it.
#[derive(Clone, Copy, Debug)]
struct LastRun {
    choice: Choice,
    report: Option<FrameReport>,
}

/// What the lab keeps while a scene replaces the gallery's shell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LabState {
    /// The frame on the whole surface, or none while the shell is shown.
    shown: Signal<Option<Choice>>,
    /// The scroll offset of the list of frames.
    offset: Signal<f32>,
    /// The scroll offset of the List page that S1's frames open.
    list_offset: Signal<f32>,
    last_run: Signal<Option<LastRun>>,
    pub(crate) sequence: Signal<Option<SequenceResult>>,
    looks: LookSwitch,
    navigation: Navigation,
}

impl LabState {
    /// Starts with `shown` on the whole surface, or with the shell. `glass` is what the Look
    /// control's "Glass" installs.
    pub(crate) fn starting_at(
        shown: Option<Choice>,
        glass: Look,
        navigation: Navigation,
    ) -> LabState {
        LabState {
            shown: signal(shown),
            offset: signal(0.0),
            list_offset: signal(0.0),
            last_run: signal(None),
            sequence: signal(None),
            looks: LookSwitch::new(glass, navigation.layout),
            navigation,
        }
    }

    /// Leaves the frame for the Lab page, from whichever tab or row it was opened.
    fn close_frame(self) {
        self.navigation.select(Page::Lab);
        self.navigation.show_tab(Tab::Lab);
        self.shown.set(None);
    }

    /// The scroll offset of the List page that S1's frames open.
    #[cfg(test)]
    pub(crate) fn list_offset(self) -> f32 {
        self.list_offset.get_untracked()
    }

    pub(crate) fn shown(self) -> Option<Choice> {
        self.shown.get()
    }

    pub(crate) fn looks(self) -> LookSwitch {
        self.looks
    }
}

/// A run of frames: its counter and the ticker that steps it.
#[derive(Clone, Copy, Debug)]
struct Run {
    done: Signal<u32>,
    ticker: Ticker,
}

/// A run of `frames` frames. It then waits for the first report that is newer than the one seen
/// [`REPORT_LAG_FRAMES`] calls after the last frame, and gives it to `on_done`, or `None` after
/// [`REPORT_WAIT_MS`].
fn new_run(
    frames: u32,
    report: Signal<Option<FrameReport>>,
    on_done: impl Fn(Option<FrameReport>) + 'static,
) -> Run {
    let done = signal(0);
    let mut waited_ms = 0.0_f32;
    let mut calls_after_last = 0_u32;
    let mut baseline: Option<Option<FrameReport>> = None;
    let ticker = ticker(move |dt_ms| {
        let n = done.get_untracked();
        if n < frames {
            done.set(n + 1);
            if n + 1 == frames {
                (waited_ms, calls_after_last, baseline) = (0.0, 0, None);
            }
            return true;
        }
        waited_ms += dt_ms;
        calls_after_last += 1;
        let now = report.get_untracked();
        // Reports up to here can miss the last frames.
        if calls_after_last == REPORT_LAG_FRAMES {
            baseline = Some(now);
        }
        if baseline.is_some_and(|b| b != now) {
            on_done(now);
            return false;
        }
        if waited_ms >= REPORT_WAIT_MS as f32 {
            on_done(None);
            return false;
        }
        true
    });
    Run { done, ticker }
}

/// Starts a run from 0. Does nothing while one is running.
fn start(run: Run) {
    if !run.ticker.is_running() {
        run.done.set(0);
        run.ticker.start();
    }
}

/// What a scene on the surface starts once its steps are applied.
#[derive(Clone, Copy)]
enum SurfaceRun {
    Frames(Run),
    Sequence(Ticker),
}

impl SurfaceRun {
    fn start(self) {
        match self {
            SurfaceRun::Frames(run) => start(run),
            SurfaceRun::Sequence(counter) => counter.start(),
        }
    }
}

/// The device scripts recognise this page by the first words.
const CAPTION: &str =
    "Choose a frame. It fills the screen, runs 20 frames, then rests; Back returns here.";

const S1_FOOTER: &str = "S1 opens the List page inside the shell and runs nothing.";

const BACK_FOOTER: &str =
    "After Back the list slides in like a pushed page and takes no tap for 150 ms.";

fn sequence_label() -> String {
    format!("Run S6 × {SEQUENCE_TURNS}")
}

/// The frame's name for screen readers. Several scenes have a frame called "top", so it starts with
/// the scene's.
fn frame_label(c: Choice) -> String {
    format!("{}: {}", c.scene.name(), c.scene.frames()[c.frame].name)
}

fn last_run_text(last: &Option<LastRun>) -> String {
    match last {
        Some(l) => format!(
            "Last run, {}{}: {}: {}",
            l.choice.scene.name(),
            if l.choice.island {
                " (island dialog)"
            } else {
                ""
            },
            l.choice.scene.frames()[l.choice.frame].name,
            times_line(&l.report)
        ),
        None => "No run yet: a shown frame runs 20 frames and keeps its numbers here.".to_owned(),
    }
}

fn last_sequence_text(last: &Option<SequenceResult>) -> String {
    match last {
        Some(result) => result.to_string(),
        None => format!(
            "No sequence yet: {} shows S6 and counts {SEQUENCE_STEPS} spinner steps, then keeps its numbers here.",
            sequence_label()
        ),
    }
}

/// The UI thread, render, GPU and median replay times in ns.
fn times(report: &Option<FrameReport>) -> [Option<u64>; 4] {
    match report {
        Some(r) => [
            Some(r.ui_ns),
            Some(r.render_ns),
            r.gpu_ns,
            r.replay_median_ns,
        ],
        None => [None; 4],
    }
}

fn times_line(report: &Option<FrameReport>) -> String {
    let [ui, render, gpu, replay] = times(report).map(ms);
    format!("ui {ui} ms · render {render} ms · gpu {gpu} ms · replay {replay} ms")
}

fn cost_counts(report: &Option<FrameReport>) -> String {
    let (instances, batches, draws) = match report {
        Some(r) => (
            r.cost.instances.to_string(),
            r.cost.batches.to_string(),
            r.cost.draws.to_string(),
        ),
        None => ("--".to_owned(), "--".to_owned(), "--".to_owned()),
    };
    format!("{instances} instances · {batches} batches · {draws} draws")
}

fn overdraw_text(report: &Option<FrameReport>) -> String {
    report.as_ref().map_or_else(
        || "overdraw --".to_owned(),
        |r| format!("overdraw {:.2}", r.cost.overdraw()),
    )
}

/// `ns` in ms with two decimals.
fn ms(ns: Option<u64>) -> String {
    ns.map_or_else(|| "--".to_owned(), |n| format!("{:.2}", n as f64 / 1e6))
}

/// Turns the host's statistics line on while the page is open. It stays on while a frame replaces
/// the page, since the frame's run reads the report that comes with the line. Call it above the
/// layout's tree, so that a layout switch does not turn it off.
pub(super) fn show_stats_while_open(g: Gallery) {
    let (env, lab) = (g.env, g.lab);
    env.show_frame_stats.set(true);
    on_cleanup(move || {
        if lab.shown.get_untracked().is_none() {
            env.show_frame_stats.set(false);
        }
    });
}

/// The host's statistics line. Hidden from screen readers, as it changes with every frame.
pub(super) fn stats_line(g: Gallery) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        let stats = g.env.frame_stats;
        let line = text(move || {
            stats.with(|s| {
                if s.is_empty() {
                    crate::NO_STATS.to_owned()
                } else {
                    s.clone()
                }
            })
        })
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
        .max_lines(1)
        .build(cx);
        cx.set_children(e, &[line]);
        cx.bind_layout(e, || LayoutStyle {
            padding: Edges::all(SPACE.xs),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        hide_from_readers(cx, e);
        e
    }
}

/// The step of `c` that only the host can make, as a note for its row.
fn missing_step(c: Choice) -> Option<String> {
    let frames = &c.scene.frames()[..=c.frame];
    let frame = &frames[c.frame];
    let own = |f: fn(&Step) -> bool| frame.steps.iter().any(f);
    let font_scale = frames
        .iter()
        .flat_map(|f| f.steps)
        .rev()
        .find_map(|s| match s {
            Step::FontScale(v) => Some(*v),
            _ => None,
        });
    if let Some(v) = font_scale {
        return Some(format!("Set the font scale to {v} in the system settings"));
    }
    if own(|s| matches!(s, Step::BackHeld(_))) {
        return Some("A held back is the system's gesture; this shows the page at rest".to_owned());
    }
    if own(|s| matches!(s, Step::Frames(_))) && !frame.at_rest {
        let motion = match c.scene {
            SceneId::IslandDialog => "The dialog's motion",
            _ => "The slide",
        };
        return Some(format!("{motion} runs at once and ends at rest"));
    }
    if own(|s| matches!(s, Step::NextDeadline)) {
        let by_itself = match frame.timer {
            Some(Timer::Caret) => "The caret blinks by itself",
            Some(Timer::Spinner) => "The spinner steps by itself",
            Some(Timer::BackTimeout) | None => return None,
        };
        return Some(by_itself.to_owned());
    }
    None
}

/// S1 opens the List page, scrolled. Every other scene fills the surface.
fn choose(g: Gallery, c: Choice) {
    if c.scene != SceneId::List {
        g.lab.shown.set(Some(c));
        return;
    }
    let offset = g.lab.list_offset;
    offset.set(0.0);
    let controls = Controls {
        offset,
        ..Controls::new()
    };
    apply_steps(c, controls, g.env.scale.get_untracked());
    g.nav.push(move || list::screen_at(g, offset));
}

/// The frame `c` on the whole surface. Back closes an open dialog, then pops the scene's inner
/// page, then returns to the Lab page.
pub(crate) fn surface(lab: LabState, c: Choice) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let controls = Controls {
            interactive: c.interactive,
            island: c.island,
            blended_dim: c.blended_dim,
            settled: c.scene.frames()[c.frame].at_rest,
            ..Controls::new()
        };
        let holder = cx.element();
        crate::bind_fill(cx, holder);
        let scene = view(c.scene, controls).build(cx);
        cx.set_children(holder, &[scene]);
        let env = cx.env();
        let (scale, report) = (env.scale.get_untracked(), env.frame_report);
        let surface_run = if c.sequence {
            let keep = move |result| {
                lab.sequence.set(Some(result));
                log_result(result);
            };
            SurfaceRun::Sequence(new_sequence(report, keep))
        } else {
            // A run that timed out has no report: the one on the signal is older.
            let keep = move |report| lab.last_run.set(Some(LastRun { choice: c, report }));
            SurfaceRun::Frames(new_run(c.run_frames, report, keep))
        };
        after(0, move || {
            apply_steps(c, controls, scale);
            surface_run.start();
        });
        // After the scene's own handler, so `App::can_go_back` reads this one.
        cx.on_back(holder, signal(true), move |e| {
            back_from_scene(lab, controls, e)
        });
        holder
    }
}

/// Handles every back event. Only the end of the gesture acts, since a scene shows no predictive
/// back.
fn back_from_scene(lab: LabState, controls: Controls, e: BackEvent) -> bool {
    if e == BackEvent::Invoked {
        match controls.nav.get_untracked() {
            Some(inner) if inner.depth() > 1 => {
                inner.pop();
            }
            _ => lab.close_frame(),
        }
    }
    true
}

/// Applies the steps of every frame up to the chosen one, since each leads on from the last.
fn apply_steps(c: Choice, controls: Controls, scale: f32) {
    for frame in &c.scene.frames()[..=c.frame] {
        for &step in frame.steps {
            controls.apply(step, scale);
        }
    }
}
