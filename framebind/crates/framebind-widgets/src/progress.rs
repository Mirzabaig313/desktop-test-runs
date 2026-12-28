//! Progress indicators: [`spinner`] and [`progress_bar`].
//!
//! They move in steps of the frame clock, and the ticker
//! [sleeps](framebind_core::Ticker::sleep_until) between steps, so the app draws a frame only when
//! the picture changes. Each paint starts the ticker, which stops itself at its first call after no
//! paint: outside a scroll view, under another screen, or once removed. The system setting that
//! removes animations has no effect on them.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Painter, Rgba, Role, Semantics,
    Signal, Ticker, View, frame_time, ticker,
};

use crate::containers::hidden;
use crate::icon::{ICON_SIZE, square};
use crate::look::theme_source;
use crate::theme::{RADIUS, SPACE, TypeRole, faded};
use crate::{TextValue, row, text};

const DOTS: u8 = 8;
/// The lead dot goes round once in this time.
const SPIN_MS: f32 = 1_000.0;
/// A dot's diameter as a share of the spinner's side.
const DOT_SHARE: f32 = 0.2;
/// The opacity of the last dot. The lead dot has 1.
const TAIL_OPACITY: f32 = 0.2;
/// In dp.
const BAR_HEIGHT: f32 = 4.0;
/// One sweep of an indeterminate bar's segment across the track.
const SWEEP_MS: f32 = 1_500.0;
/// How often a second the sweep is drawn. Drawing it at 120 Hz would cost about half a CPU core on
/// a phone. At 32 its steps are 31.25 ms, so the spinner's steps of 125 ms fall on them, and both
/// on one screen share their frames.
const SWEEP_FPS: u32 = 32;
/// The rate while the host asks to save power
/// ([`Env::power_saving`](framebind_core::Env::power_saving)).
const SLOW_SWEEP_FPS: u32 = 16;
const SWEEP_STEPS: u32 = steps_per_sweep(SWEEP_FPS);
const SLOW_SWEEP_STEPS: u32 = steps_per_sweep(SLOW_SWEEP_FPS);

/// The steps of one sweep at `fps`. It checks at compile time that a sweep is a whole number of
/// steps of whole nanoseconds, and that each step of the spinner falls on one of them.
const fn steps_per_sweep(fps: u32) -> u32 {
    assert!((SWEEP_MS as u32 * fps).is_multiple_of(1_000));
    let steps = SWEEP_MS as u32 * fps / 1_000;
    assert!((SWEEP_MS as u64 * 1_000_000).is_multiple_of(steps as u64));
    assert!(
        (SPIN_MS as u64 * 1_000_000 / DOTS as u64)
            .is_multiple_of(SWEEP_MS as u64 * 1_000_000 / steps as u64)
    );
    steps
}
/// As a share of the track's width.
const SEGMENT_SHARE: f32 = 0.4;

/// The steps of a [`PaintedClock`], counted on the frame clock. All clocks of the app step
/// together, and a late frame does not shift the later steps. The slow steps are multiples of the
/// normal ones, so a change of mode never moves the phase back.
#[derive(Clone, Copy)]
struct Steps {
    now: Signal<i64>,
    saving: Signal<bool>,
    step_ns: i64,
    count: i64,
    slow_step_ns: i64,
    slow_count: i64,
}

impl Steps {
    /// `count` steps per `period_ms`, and `slow_count` while saving power.
    fn new(cx: &BuildCx, period_ms: f32, count: u32, slow_count: u32) -> Steps {
        let step = |n: u32| ((f64::from(period_ms) * 1e6 / f64::from(n.max(1))) as i64).max(1);
        Steps {
            now: frame_time(),
            saving: cx.env().power_saving,
            step_ns: step(count),
            count: i64::from(count.max(1)),
            slow_step_ns: step(slow_count),
            slow_count: i64::from(slow_count.max(1)),
        }
    }

    /// The phase (0 to 1) at frame time `t`, and the time of the next step. Untracked, so a change
    /// of the power mode applies from the next step.
    fn at(self, t: i64) -> (f32, i64) {
        let (step_ns, count) = if self.saving.get_untracked() {
            (self.slow_step_ns, self.slow_count)
        } else {
            (self.step_ns, self.count)
        };
        let step = t.div_euclid(step_ns);
        let index = step.rem_euclid(count);
        let next = (step + 1).saturating_mul(step_ns);
        (index as f32 / count as f32, next)
    }
}

/// A clock that runs only while its owner is painted. `phase` goes from 0 to 1 in equal steps,
/// again and again.
///
/// The phase is a plain cell. A frame in which the ticker runs is painted whole, so the owner reads
/// the new phase without a signal.
#[derive(Clone)]
struct PaintedClock {
    /// Set by each paint and taken by each call of the ticker.
    painted: Rc<Cell<bool>>,
    motion: Ticker,
    foreground: Signal<bool>,
    phase: Rc<Cell<f32>>,
    steps: Steps,
}

impl PaintedClock {
    /// A stopped clock in the current scope.
    fn new(cx: &BuildCx, period_ms: f32, count: u32, slow_count: u32) -> PaintedClock {
        let painted = Rc::new(Cell::new(false));
        let foreground = cx.env().foreground;
        let phase = Rc::new(Cell::new(0.0_f32));
        let steps = Steps::new(cx, period_ms, count, slow_count);
        let (seen, at_phase) = (Rc::clone(&painted), Rc::clone(&phase));
        let me: Rc<Cell<Option<Ticker>>> = Rc::default();
        let handle = Rc::clone(&me);
        let motion = ticker(move |_| {
            // Not painted since the last call, or in the background.
            if !seen.replace(false) || !foreground.get_untracked() {
                return false;
            }
            let (next, next_step_ns) = steps.at(steps.now.get_untracked());
            if let Some(me) = handle.get() {
                me.sleep_until(next_step_ns);
            }
            at_phase.set(next);
            true
        });
        me.set(Some(motion));
        PaintedClock {
            painted,
            motion,
            foreground,
            phase,
            steps,
        }
    }

    /// Call it in every paint of the owner, before it reads the phase. It starts a stopped clock at
    /// the frame clock's current step.
    fn painted(&self) {
        self.painted.set(true);
        if self.foreground.get() && !self.motion.is_running() {
            let (phase, next_step_ns) = self.steps.at(self.steps.now.get_untracked());
            self.phase.set(phase);
            self.motion.start();
            self.motion.sleep_until(next_step_ns);
        }
    }
}

/// See [`spinner`].
#[must_use]
pub struct Spinner {
    size: f32,
    label: Option<Rc<dyn Fn() -> String>>,
    words: Option<TextValue>,
}

/// Eight dots on a circle, for work of unknown length. It is 24 dp wide and does not grow with the
/// font scale.
///
/// It draws eight frames a second, and none while it is off the screen or the app is in the
/// background.
///
/// Screen readers read it as a progress indicator with the name "Loading", or with its
/// [text](Spinner::text) as the name.
pub fn spinner() -> Spinner {
    Spinner {
        size: ICON_SIZE,
        label: None,
        words: None,
    }
}

impl Spinner {
    /// The side of its square, in dp. 24 by default.
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// The name for screen readers. It wins over the [text](Spinner::text). Say what is loading
    /// when the screen shows more than one spinner.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Words beside the spinner, such as "Signing in". They are also its name for screen readers
    /// unless [`label`](Spinner::label) sets another.
    pub fn text(mut self, t: impl Into<TextValue>) -> Self {
        self.words = Some(t.into());
        self
    }
}

impl View for Spinner {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Spinner { size, label, words } = self;
        let Some(words) = words else {
            return build_dots(cx, size, label.unwrap_or_else(default_label));
        };
        let name = label.unwrap_or_else(|| words.clone().into_reader());
        row((
            move |cx: &mut BuildCx| build_dots(cx, size, name),
            move |cx: &mut BuildCx| {
                let e = text(words).style(TypeRole::Label).build(cx);
                // The progress indicator already has the words as its name.
                cx.bind_semantics(e, hidden);
                e
            },
        ))
        .align(Align::Center)
        .gap(SPACE.s)
        .build(cx)
    }
}

fn default_label() -> Rc<dyn Fn() -> String> {
    Rc::new(|| "Loading".to_owned())
}

fn build_dots(cx: &mut BuildCx, size: f32, label: Rc<dyn Fn() -> String>) -> ElementId {
    let source = theme_source(cx);
    // The same when saving power, as a slower spinner would look stuck.
    let clock = PaintedClock::new(cx, SPIN_MS, u32::from(DOTS), u32::from(DOTS));
    let e = cx.canvas(square(size), move |p| {
        clock.painted();
        let ink = source.get().colors.primary;
        // Which dot leads.
        let lead = (clock.phase.get() * f32::from(DOTS)) as u8 % DOTS;
        dots(p, ink, lead);
    });
    cx.bind_semantics(e, move || Semantics {
        role: Role::ProgressIndicator,
        label: Some(label()),
        ..Semantics::default()
    });
    e
}

/// Clockwise from the top. `lead` is the most opaque.
fn dots(p: &mut Painter<'_>, ink: Rgba, lead: u8) {
    let (w, h) = p.size();
    let side = w.min(h);
    let dot = side * DOT_SHARE;
    let radius = (side - dot) / 2.0;
    let (cx, cy) = (w / 2.0, h / 2.0);
    for i in 0..DOTS {
        let angle = TAU * f32::from(i) / f32::from(DOTS);
        let (x, y) = (cx + radius * angle.sin(), cy - radius * angle.cos());
        let behind = (lead + DOTS - i) % DOTS;
        let opacity = 1.0 - (1.0 - TAIL_OPACITY) * f32::from(behind) / f32::from(DOTS - 1);
        let rect = PaintRect::new(x - dot / 2.0, y - dot / 2.0, dot, dot);
        p.fill_rect(rect, [dot / 2.0; 4], faded(ink, opacity));
    }
}

/// A progress bar: see [`progress_bar`].
#[must_use]
pub struct ProgressBar {
    value: Rc<dyn Fn() -> Option<f32>>,
    label: Rc<dyn Fn() -> String>,
}

/// A thin bar across its parent's width. `value` returns the share that is done, from 0 to 1, or
/// `None` for work of unknown length, which shows a segment that sweeps across the track.
///
/// The sweep draws 32 frames a second, or 16 while the host asks to save power, and none while the
/// bar is off the screen or the app is in the background.
///
/// Screen readers read it as a progress indicator with the name "Progress" ([`ProgressBar::label`])
/// and the percentage as its value. Changes are not announced.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::progress_bar;
///
/// /// `None` is a wait of unknown length.
/// fn app() -> impl View {
///     let done = signal(Some(0.4_f32));
///     progress_bar(move || done.get()).label("Upload")
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn progress_bar(value: impl Fn() -> Option<f32> + 'static) -> ProgressBar {
    ProgressBar {
        value: Rc::new(value),
        label: Rc::new(|| "Progress".to_owned()),
    }
}

impl ProgressBar {
    /// The name for screen readers. Say what the bar measures, such as "Upload".
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into().into_reader();
        self
    }
}

/// NaN is 0.
fn clamp_share(v: f32) -> f32 {
    // `<= 0.0` also catches -0.0, which would be read out as "-0%".
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v.min(1.0)
    }
}

impl View for ProgressBar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let ProgressBar { value, label } = self;
        let source = theme_source(cx);
        let clock = PaintedClock::new(cx, SWEEP_MS, SWEEP_STEPS, SLOW_SWEEP_STEPS);
        let style = LayoutStyle {
            width: Dimension::Percent(100.0),
            height: Dimension::Dp(BAR_HEIGHT),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let read = Rc::clone(&value);
        let e = cx.canvas(style, move |p| {
            let theme = source.get();
            let c = theme.colors;
            let accent = c.get(theme.controls.accent_fill);
            let (w, h) = p.size();
            let round = [RADIUS.full.min(h / 2.0); 4];
            p.fill_rect(PaintRect::new(0.0, 0.0, w, h), round, c.outline);
            match read() {
                Some(v) => {
                    // Stops the sweep now and not a step later.
                    clock.motion.stop();
                    let filled = w * clamp_share(v);
                    p.fill_rect(PaintRect::new(0.0, 0.0, filled, h), round, accent);
                }
                None => {
                    clock.painted();
                    let segment = w * SEGMENT_SHARE;
                    let x = -segment + (w + segment) * clock.phase.get();
                    // The canvas clips to its box, so the segment slides in and out at the ends.
                    p.fill_rect(PaintRect::new(x, 0.0, segment, h), round, accent);
                }
            }
        });
        cx.bind_semantics(e, move || Semantics {
            role: Role::ProgressIndicator,
            label: Some(label()),
            value: value().map(|v| format!("{}%", (clamp_share(v) * 100.0).round())),
            ..Semantics::default()
        });
        e
    }
}
