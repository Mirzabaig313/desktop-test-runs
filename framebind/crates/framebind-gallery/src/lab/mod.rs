//! The Lab page: the renderer's scene set on the phone, one frame at a time, with the numbers
//! of the frame report and a run of 20 frames for the lab's replay mode.
//!
//! The page lists every frame of every scene ([`SceneId::ALL`]). A frame of S2 to S13 or of a
//! calibration scene is shown on the whole surface: the gallery swaps its shell (the safe
//! area, the navigator) for the scene's own root ([`surface`]), so the picture is
//! the one the scene-set tests draw. The scene's own steps of the frames up to the chosen one
//! are applied ([`Controls::apply`]); the host's steps (the font scale, a held back, time) are
//! not, and the page names each frame that lacks one. S1 is the List page itself, pushed on
//! the gallery's navigator with its scroll offset set, inside the shell the meter measures.
//!
//! The scene starts a run of [`RUN_FRAMES`] frames by itself, with nothing drawn for it: a
//! ticker draws that many frames, then waits for a frame report written after the last of
//! them (at most [`REPORT_WAIT_MS`]), keeps that report as the "last run" and rests. System
//! Back leaves the scene for the Lab page. The page itself has a "Run 20 frames" button with a
//! counter, for the run on the list.
//!
//! The "Run S6 × 30" button shows S6 on the whole surface and counts its spinner's steps
//! ([`sequence`]): ten steps, thirty times, 300 in all, one frame at each of the spinner's own
//! deadlines, not a frame at every vsync. It measures the GPU time and the damage of live
//! frames while S6's spinner steps. When the 300th step is drawn it keeps one line, `sequence
//! scene=6 frames=<n> gpu_median_ns=<n> p90_ns=<n> damage_pixels=<n>`, shown on the Lab page
//! after Back and handed to the host's log as up to four fixed warning kinds (an app has no
//! other way to log; the two GPU kinds are left out when no report held a time), and then the
//! scene rests with only its own spinner's timer. Leaving before the end keeps and logs
//! nothing. The numbers are from the frame reports that arrive during the run, through the same
//! lag as the 20-frame run ([`REPORT_LAG_FRAMES`]); the host sends at most one a second, so a
//! run has about 37 of them, and `damage_pixels` is the sum over those (0 with the stage off).
//!
//! The page shows the host's statistics line under the report's numbers, and turns the line
//! on ([`framebind_core::Env::show_frame_stats`]) while it is open: the host formats a line and
//! writes the report only for an app that shows them. A frame chosen on the page keeps it on,
//! since a run's numbers come from that report; a gallery started on a frame
//! ([`crate::LabStart`]) leaves it off until the Lab page opens.
//!
//! The Look control ([`look`]) is a segmented control with "Glass" and "Soft". A tap installs a
//! look for the whole app with `set_look` and writes the gallery's layout: the gallery's widgets
//! repaint, and a page with a tree for each layout (Home, Pages, Fields and Lab, this control's
//! own page among them) is built again once, in the other tree. "Glass" installs the look the
//! gallery was given for it ([`crate::gallery_with_looks`]) and the Glass layout; "Soft" installs
//! `SOFT` and the Soft layout. The control shows the gallery's layout as its choice, so it is
//! right at start, and the layout outlives the page.
//!
//! The page is fixed text, numbers and scene fixtures only.

use framebind_core::{
    BackEvent, BuildCx, Edges, ElementId, FrameReport, LayoutStyle, Semantics, Signal, Ticker,
    View, after, on_cleanup, signal, ticker,
};
use framebind_widgets::{ColorRole, Look, SPACE, TypeRole, text};

use crate::scene_set::{Calibration, Controls, SceneId, Step, Timer, view};
use crate::tab_form::{Navigation, Tab};
use crate::{Gallery, Page, list};

pub(crate) mod glass;
mod look;
mod page;
pub(crate) mod sequence;

pub(crate) use page::{pushed, screen};

pub(crate) use look::LookSwitch;
use sequence::{SEQUENCE_STEPS, SEQUENCE_TURNS, SequenceResult, log_result, new_sequence};

/// How many frames a run steps: the lab's replay window.
pub(crate) const RUN_FRAMES: u32 = 20;
/// How many frames the start `open=glass_weight` runs: at 120 a second for five seconds or more, so the
/// host's report, one a second, and the replay mode's line, one for 20 frames, come many times.
pub(crate) const GLASS_WEIGHT_FRAMES: u32 = 600;
/// How long a run waits, after its last frame, for a report written after that frame, in ms.
/// The host writes a report at most once a second, so a bit more than that.
pub(crate) const REPORT_WAIT_MS: u32 = 1_500;
/// How many frames after the 20th a report must be written after to count: the 20th itself,
/// which a report cannot hold until it has drawn, and the one the render thread is recording.
pub(crate) const REPORT_LAG_FRAMES: u32 = 2;

/// A frame the page shows: a scene and the index of one of its frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    scene: SceneId,
    frame: usize,
    /// True for the S6 sequence: S6's first frame, run as a sequence of spinner steps and not as
    /// a run of 20 frames.
    sequence: bool,
    /// True when the scene's own buttons do something (S3's "Done", S7's "Open"): only the
    /// starts the lab property's `open` key gives set it. A frame the Lab page shows has none,
    /// so the scene-set tests and the page draw the scene exactly as they always have.
    interactive: bool,
    /// True when S3's dialog moves as the island: the start `open=s9` gives. The Lab page's own
    /// S9 frames are the scene S9, which is always the island, so they leave it false.
    island: bool,
    /// True when S7's navigator draws its dim as a black layer over the page below: the start
    /// `open=s7,dim=blend` gives. The Lab page's own S7 frames leave it false.
    blended_dim: bool,
    /// How many frames the scene's run steps.
    run_frames: u32,
}

impl Choice {
    /// `frame` of `scene`, a frame of 20 with the scene's buttons doing nothing: how the Lab
    /// page shows every frame.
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

    /// The start `open=glass_weight` gives: the calibration scene of the glass class, drawn for
    /// [`GLASS_WEIGHT_FRAMES`] frames.
    pub(crate) fn glass_weight() -> Choice {
        Choice {
            run_frames: GLASS_WEIGHT_FRAMES,
            ..Choice::of(SceneId::Calibration(Calibration::Glass), 0)
        }
    }

    /// The S6 sequence: S6 at rest, its spinner's steps counted.
    fn s6_sequence() -> Choice {
        Choice {
            sequence: true,
            ..Choice::of(SceneId::SmallChange, 0)
        }
    }

    /// The frame the Lab page labels "S6 Small change: at rest", as a frame of 20 and not as
    /// the sequence.
    pub(crate) fn s6_at_rest() -> Choice {
        Choice::of(SceneId::SmallChange, 0)
    }

    /// The frame the Lab page labels "S2 Card feed: top": the feed at its first card, a frame of
    /// 20 like any other.
    pub(crate) fn s2_top() -> Choice {
        Choice::of(SceneId::CardFeed, 0)
    }

    /// The frame the Lab page labels "S3 Stacked sheets: sheet": the sheet shown and the dialog
    /// closed, with "Done" opening the dialog and the dialog's "Close" closing it.
    pub(crate) fn s3_sheet() -> Choice {
        Choice {
            interactive: true,
            ..Choice::of(SceneId::StackedSheets, 1)
        }
    }

    /// The start `open=s9` gives: S3's "sheet" frame with the dialog in the island motion, with
    /// "Done" opening the dialog and the dialog's "Close" closing it.
    pub(crate) fn s9_sheet() -> Choice {
        Choice {
            island: true,
            ..Choice::s3_sheet()
        }
    }

    /// The frame the Lab page labels "S7 Transition: feed": the navigator on the card feed, with
    /// each card's "Open" pushing the text page.
    pub(crate) fn s7_feed() -> Choice {
        Choice {
            interactive: true,
            ..Choice::of(SceneId::Transition, 0)
        }
    }

    /// The start `open=s7,dim=blend` gives: S7's "feed" frame with the navigator's dim drawn as
    /// a black layer over the page below.
    pub(crate) fn s7_feed_blended_dim() -> Choice {
        Choice {
            blended_dim: true,
            ..Choice::s7_feed()
        }
    }
}

/// A finished run on the whole surface: its frame and the report that arrived after it.
#[derive(Clone, Copy, Debug)]
struct LastRun {
    choice: Choice,
    report: Option<FrameReport>,
}

/// What the lab keeps while the gallery swaps its shell for a scene: the gallery owns it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LabState {
    /// The frame on the whole surface, or none while the gallery shows its shell.
    shown: Signal<Option<Choice>>,
    /// The scroll offset of the list of frames.
    offset: Signal<f32>,
    /// The scroll offset of the List page that S1's frames open.
    list_offset: Signal<f32>,
    last_run: Signal<Option<LastRun>>,
    /// The numbers of the last finished S6 sequence.
    pub(crate) sequence: Signal<Option<SequenceResult>>,
    /// The Look control's looks and its choice.
    looks: LookSwitch,
    /// The gallery's tab, page and layout: a frame's Back shows the Lab tab.
    navigation: Navigation,
}

impl LabState {
    /// The state with `shown` on the whole surface from the start, or the shell when none, and a
    /// Look control whose "Glass" segment installs `glass` and the Glass layout in `navigation`.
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

    /// Takes the frame off the surface and shows the Lab page: the shell is built again with the
    /// page the frame was opened from, whichever tab or row that page was in.
    fn close_frame(self) {
        self.navigation.select(Page::Lab);
        self.navigation.show_tab(Tab::Lab);
        self.shown.set(None);
    }

    /// The scroll offset of the List page that S1's frames open, in dp.
    #[cfg(test)]
    pub(crate) fn list_offset(self) -> f32 {
        self.list_offset.get_untracked()
    }

    /// The frame on the whole surface, tracked.
    pub(crate) fn shown(self) -> Option<Choice> {
        self.shown.get()
    }

    /// The Look control's looks and choice, which the Plugins page's accent switch shares.
    pub(crate) fn looks(self) -> LookSwitch {
        self.looks
    }
}

/// The run of frames: the counter the page shows and the ticker that steps it.
#[derive(Clone, Copy, Debug)]
struct Run {
    done: Signal<u32>,
    ticker: Ticker,
}

/// A run that calls `on_done` once it ends, with the report that arrived after the run's last
/// frames, or `None` when none did in time. It steps `frames` frames, one per call, then
/// goes on until `report` holds a value other than the one [`REPORT_LAG_FRAMES`] calls after
/// the last frame, or [`REPORT_WAIT_MS`] have passed. The report that ends it covers a window
/// of frames drawn up to its write, so it can hold the last frames of the scene, not exactly
/// the run's first `frames`.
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
        // The frames drawn after the last of them are not in a report written before they draw.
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

/// Starts a run from 0. A tap while one runs does nothing.
fn start(run: Run) {
    if !run.ticker.is_running() {
        run.done.set(0);
        run.ticker.start();
    }
}

/// The run a scene on the surface starts once its steps are applied.
#[derive(Clone, Copy)]
enum SurfaceRun {
    /// A run of the choice's frames.
    Frames(Run),
    /// The S6 sequence's counter.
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

/// What a tap on a frame does, in a line: the page's caption, which stays in view above the
/// list. Its first words are what the battery script reads to tell this page from S6.
const CAPTION: &str =
    "Choose a frame. It fills the screen, runs 20 frames, then rests; Back returns here.";

/// The footer under S1's frame rows: S1 is the one scene that does not fill the surface.
const S1_FOOTER: &str = "S1 opens the List page inside the shell and runs nothing.";

/// The footer at the page's end: how the list comes back after Back.
const BACK_FOOTER: &str =
    "After Back the list slides in like a pushed page and takes no tap for 150 ms.";

/// The label of the sequence button.
fn sequence_label() -> String {
    format!("Run S6 × {SEQUENCE_TURNS}")
}

/// The name of the frame `c`, which accessibility services read: every scene has a frame called
/// "top", so the scene's name goes with it.
fn frame_label(c: Choice) -> String {
    format!("{}: {}", c.scene.name(), c.scene.frames()[c.frame].name)
}

/// The numbers of the last run on the whole surface.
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

/// The numbers of the last finished S6 sequence, as the line the host logs them in.
fn last_sequence_text(last: &Option<SequenceResult>) -> String {
    match last {
        Some(result) => result.to_string(),
        None => format!(
            "No sequence yet: {} shows S6 and counts {SEQUENCE_STEPS} spinner steps, then keeps its numbers here.",
            sequence_label()
        ),
    }
}

/// The report's UI thread, render, GPU and replay median times in ns, each `None` while the host
/// has sent no report or the report holds no such time.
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

/// The four times in a line, in ms.
fn times_line(report: &Option<FrameReport>) -> String {
    let [ui, render, gpu, replay] = times(report).map(ms);
    format!("ui {ui} ms · render {render} ms · gpu {gpu} ms · replay {replay} ms")
}

/// The scene's counts, or dashes while the host has sent no report.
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

/// The scene's overdraw factor, or a dash.
fn overdraw_text(report: &Option<FrameReport>) -> String {
    report.as_ref().map_or_else(
        || "overdraw --".to_owned(),
        |r| format!("overdraw {:.2}", r.cost.overdraw()),
    )
}

/// `ns` in ms with two decimals, or `--` when there is none.
fn ms(ns: Option<u64>) -> String {
    ns.map_or_else(|| "--".to_owned(), |n| format!("{:.2}", n as f64 / 1e6))
}

/// Turns the host's statistics line on while the page is open: the host formats one only for an
/// app that shows it. The page turns it off when it goes, unless a frame fills the surface in its
/// place (the gallery swaps its shell for the frame, and the frame's run reads the report the
/// host writes with the line). Called in the page's own scope, above its layout's tree, so a
/// layout switch, which drops the old tree after it builds the new one, leaves the line on.
pub(super) fn show_stats_while_open(g: Gallery) {
    let (env, lab) = (g.env, g.lab);
    env.show_frame_stats.set(true);
    on_cleanup(move || {
        if lab.shown.get_untracked().is_none() {
            env.show_frame_stats.set(false);
        }
    });
}

/// The statistics line, one line high, with [`crate::NO_STATS`] until the host sends the first
/// one ([`show_stats_while_open`] turns the line on). Accessibility services skip it: it changes
/// every frame, so it would be announced without end.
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
            padding: Edges {
                top: SPACE.xs,
                end: SPACE.xs,
                bottom: SPACE.xs,
                start: SPACE.xs,
            },
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}

/// What the page cannot do for the frame: the host's steps (the font scale, a held back,
/// time), which app code cannot make. A frame that ends at rest after a host step (S7's text
/// page) is exact and lacks nothing.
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

/// A tap on a frame. S1 is the List page on the gallery's own navigator, scrolled; every other
/// scene fills the surface.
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

/// The frame `c` on the whole surface: the scene's own root, with nothing of the page around
/// it. The scene's own steps are applied once it is built (a focus and a push need its tree),
/// and the run starts with them. The holder's back handler is registered after the scene's, so
/// it is the one `App::can_go_back` reads, and it goes with the holder when the shell comes
/// back, so it never shadows the gallery's navigator. System Back closes a dialog first (a
/// dialog registers its own when it opens, after this one), then pops the transition's inner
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
            // A run that timed out has no report of its own: the one on the signal is older.
            let keep = move |report| lab.last_run.set(Some(LastRun { choice: c, report }));
            SurfaceRun::Frames(new_run(c.run_frames, report, keep))
        };
        after(0, move || {
            apply_steps(c, controls, scale);
            surface_run.start();
        });
        // Registered after the scene's, so it is the one `App::can_go_back` reads.
        cx.on_back(holder, signal(true), move |e| {
            back_from_scene(lab, controls, e)
        });
        holder
    }
}

/// System Back on a scene on the whole surface: always handled. Only the end of a back
/// gesture acts; the scene shows no predictive back.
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

/// The steps of the scene's frames up to the chosen one, in order: each frame's steps lead
/// on from the one before it.
fn apply_steps(c: Choice, controls: Controls, scale: f32) {
    for frame in &c.scene.frames()[..=c.frame] {
        for &step in frame.steps {
            controls.apply(step, scale);
        }
    }
}
