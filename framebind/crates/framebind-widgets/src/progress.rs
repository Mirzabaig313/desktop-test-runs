//! Progress indicators: the [`spinner`] and the [`progress_bar`], drawn on the canvas.
//!
//! Their motion asks for frames only while they are painted and the app is in the foreground:
//! each paint starts a ticker ([`framebind_core::Ticker::start`] sets a flag, no signal), and the
//! ticker stops itself at its first call after one that was not followed by a paint (culled
//! outside a scroll view, parked under another screen, removed). Both move in steps of the
//! frame clock, and their ticker [sleeps](framebind_core::Ticker::sleep_until) between steps,
//! so the app asks for a frame only when the picture changes: 8 a second for the spinner, 32
//! a second for the bar's sweep (`SWEEP_FPS`; 16 while the host asks to save power, read
//! from [`Env::power_saving`](framebind_core::Env::power_saving) at each step), not one per
//! display frame. Once one leaves the screen, its drawn frames stop within a step; the ticker's last
//! wake, which draws nothing, can come up to one step later, and then the app goes idle. The
//! framework does not know the system's "remove animations" setting yet, so they always move.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Painter, Rgba, Role, Semantics,
    Signal, Ticker, View, frame_time, ticker,
};

use crate::icon::ICON_SIZE;
use crate::look::theme_source;
use crate::theme::{RADIUS, SPACE, TypeRole, faded};
use crate::{TextValue, row, text};

/// The spinner's dots.
const DOTS: u8 = 8;
/// One turn of the spinner, in ms: its lead dot steps round once a second.
const SPIN_MS: f32 = 1_000.0;
/// A dot's diameter as a share of the spinner's side.
const DOT_SHARE: f32 = 0.2;
/// The faintest dot's opacity; the lead dot's is 1, and each one behind it is fainter.
const TAIL_OPACITY: f32 = 0.2;
/// A progress bar's thickness, in dp: a thin line, as Android's linear indicator.
const BAR_HEIGHT: f32 = 4.0;
/// One sweep of an indeterminate bar's segment across the track, in ms.
const SWEEP_MS: f32 = 1_500.0;
/// How many times a second an indeterminate bar's sweep is drawn. A battery trade-off: the
/// segment of a 4 dp bar moves in even steps (about 10.5 dp on a 360 dp bar), and the
/// display's own rate would cost about half a CPU core on a 120 Hz phone. 32 rather than 30:
/// its step is an exact 31.25 ms, so each of the spinner's 125 ms steps falls on a bar step,
/// and a bar and a spinner on screen together draw 32 frames a second, not 36 or 37. 64 is
/// the smoother alternative that keeps that alignment. Change it here only (the assertions
/// below say what a new value must keep).
const SWEEP_FPS: u32 = 32;
/// The sweep's rate while the host asks to save power ([`Env::power_saving`]): half of
/// [`SWEEP_FPS`], 62.5 ms steps (about 21 dp on a 360 dp bar), still on the spinner's steps.
///
/// [`Env::power_saving`]: framebind_core::Env::power_saving
const SLOW_SWEEP_FPS: u32 = 16;
/// The sweep's steps per sweep, at [`SWEEP_FPS`].
const SWEEP_STEPS: u32 = steps_per_sweep(SWEEP_FPS);
/// The sweep's steps per sweep, at [`SLOW_SWEEP_FPS`].
const SLOW_SWEEP_STEPS: u32 = steps_per_sweep(SLOW_SWEEP_FPS);

/// The steps of one sweep at `fps`, checked when the crate is built: the sweep is a whole
/// number of steps, each a whole number of ns (a rate that does not divide the period would
/// cut the last step short silently), and every spinner step (`SPIN_MS / DOTS`) lands on a
/// sweep step, so a bar and a spinner share their frames.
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
/// An indeterminate bar's segment, as a share of the track's width.
const SEGMENT_SHARE: f32 = 0.4;

/// The steps of a [`PaintedClock`]: per turn, `count` steps of `step_ns`, or while the host
/// asks to save power `slow_count` steps of `slow_step_ns`, counted on the frame clock itself,
/// so every clock of the app steps together, a late frame does not shift the steps after it,
/// and a long pause gives one step (no catching up). The slow steps are whole multiples of
/// the normal ones, so a switch of mode never moves the phase back: it goes on in larger
/// steps from the next one.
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
    /// `count` steps per `period_ms`, and `slow_count` while power saving.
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

    /// The phase (0..1, a whole number of steps) at frame time `t`, and the frame time of the
    /// next step, in the mode the host asks for now (read untracked, so neither a paint nor
    /// the ticker subscribes to it: a change applies from the next step). The ticker sleeps
    /// until that exact time ([`Ticker::sleep_until`]), so it never wakes before a boundary.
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

/// A motion clock that runs only while its owner is painted (see the module docs): `phase`
/// goes from 0 to 1 once per turn in equal steps, then round again, and the ticker sleeps
/// between steps, so the owner is drawn only when its picture changes.
///
/// The phase is a plain cell, not a signal: a frame in which the ticker runs is drawn whole
/// (though its ticker then sleeps), so the owner's paint reads each new phase anyway, and
/// a signal would only add a walk of its readers on every step. The steps touch no heap
/// (`a_spinning_spinner_does_no_ui_heap_operations` in `framebind-android`).
#[derive(Clone)]
struct PaintedClock {
    /// Set by each paint, taken by each ticker call.
    painted: Rc<Cell<bool>>,
    motion: Ticker,
    foreground: Signal<bool>,
    phase: Rc<Cell<f32>>,
    steps: Steps,
}

impl PaintedClock {
    /// A stopped clock of `count` steps per `period_ms` (`slow_count` while the host asks to
    /// save power), in the current scope (the widget's), so it goes with the widget.
    fn new(cx: &BuildCx, period_ms: f32, count: u32, slow_count: u32) -> PaintedClock {
        let painted = Rc::new(Cell::new(false));
        let foreground = cx.env().foreground;
        let phase = Rc::new(Cell::new(0.0_f32));
        let steps = Steps::new(cx, period_ms, count, slow_count);
        let (seen, at_phase) = (Rc::clone(&painted), Rc::clone(&phase));
        let me: Rc<Cell<Option<Ticker>>> = Rc::default();
        let handle = Rc::clone(&me);
        let motion = ticker(move |_| {
            // Not painted since the last call, or in the background: stop asking for frames.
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

    /// Called by every paint of the owner, before it reads the phase: notes the paint, and
    /// starts the motion while the app is in the foreground. A clock that starts takes the
    /// frame clock's step at once and sleeps to the next one, so this paint shows the right
    /// step and no frame comes outside the step rate; a running clock (asleep or not) is left
    /// as it is. Allowed in a paint callback: it reads signals (the frame time untracked), sets
    /// plain cells and a ticker's flags, and makes nothing.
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

/// A spinner: see [`spinner`].
#[must_use]
pub struct Spinner {
    size: f32,
    label: Option<Rc<dyn Fn() -> String>>,
    words: Option<TextValue>,
}

/// An indeterminate progress indicator: eight `Primary` dots on a circle, 24 dp across, whose
/// lead dot steps round once a second with the others fading behind it.
///
/// Its picture changes eight times a second, and it asks for a frame only then (not every
/// display frame); it keeps that rate while the host asks to save power
/// ([`Env::power_saving`](framebind_core::Env::power_saving)), as a slower spinner would read as
/// stuck. It moves only while it is painted and the app is in the foreground; once
/// it is not, its drawn frames stop within a step, and its last wake (which draws nothing) can
/// come up to one step later (see the module docs). To accessibility services it is a progress
/// indicator named "Loading" (see [`Spinner::label`]), or named by the words beside it (see
/// [`Spinner::text`]). It keeps its size whatever the font scale.
pub fn spinner() -> Spinner {
    Spinner {
        size: ICON_SIZE,
        label: None,
        words: None,
    }
}

impl Spinner {
    /// The side of its square, in dp; 24 by default.
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// What accessibility services call it, following what `label` reads; "Loading" by
    /// default, or the words of [`text`](Spinner::text) when it has them. Say what is loading
    /// when the screen shows more than one. A label set here wins over the words as the name.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }

    /// Words beside the spinner, in `Label` type, following what `t` reads ("Signing in"). The
    /// spinner and its words are a row [`SPACE.s`](SPACE) apart, centred on the cross axis. The
    /// words are the spinner's accessible name unless [`label`](Spinner::label) sets another, so
    /// a screen reader reads one name, on the progress indicator, and the words' own node is
    /// hidden. The spinner keeps its size at any font scale, and the words follow it.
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
                // The progress indicator carries the words.
                cx.bind_semantics(e, || Semantics {
                    hidden: true,
                    ..Semantics::default()
                });
                e
            },
        ))
        .align(Align::Center)
        .gap(SPACE.s)
        .build(cx)
    }
}

/// The name of a spinner that has neither a label nor words.
fn default_label() -> Rc<dyn Fn() -> String> {
    Rc::new(|| "Loading".to_owned())
}

/// The spinner's canvas of dots, named `label`, `size` dp square.
fn build_dots(cx: &mut BuildCx, size: f32, label: Rc<dyn Fn() -> String>) -> ElementId {
    let source = theme_source(cx);
    // Eight steps a second in either mode: a slower spinner would read as stuck.
    let clock = PaintedClock::new(cx, SPIN_MS, u32::from(DOTS), u32::from(DOTS));
    let style = LayoutStyle {
        width: Dimension::Dp(size),
        height: Dimension::Dp(size),
        shrink: 0.0,
        ..LayoutStyle::default()
    };
    let e = cx.canvas(style, move |p| {
        clock.painted();
        let ink = source.get().colors.primary;
        // The phase's step: which dot leads.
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

/// The spinner's dots, clockwise from the top, `lead` the most opaque.
fn dots(p: &mut Painter<'_>, ink: Rgba, lead: u8) {
    let (w, h) = p.size();
    let side = w.min(h);
    let dot = side * DOT_SHARE;
    let radius = (side - dot) / 2.0;
    let (cx, cy) = (w / 2.0, h / 2.0);
    for i in 0..DOTS {
        let angle = TAU * f32::from(i) / f32::from(DOTS);
        let (x, y) = (cx + radius * angle.sin(), cy - radius * angle.cos());
        // How many steps this dot is behind the lead one.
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

/// A 4 dp bar across its parent's width: an `Outline` track with a `Primary` fill.
///
/// `value` gives how far the work has got: `Some(0.0..=1.0)` fills that share of the track
/// (a value outside is clamped, NaN is 0), and `None` shows that work is under way without a
/// measure, as a segment sweeping across the track. Only that sweep moves, and only while
/// the bar is painted and the app is in the foreground (see the module docs). The sweep is
/// drawn 32 times a second, in even steps, not at the display's rate, and 16 times a second
/// while the host asks to save power ([`Env::power_saving`](framebind_core::Env::power_saving)): a
/// change applies from the next step, and the segment goes on from where it is.
///
/// To accessibility services it is a progress indicator named "Progress" (see
/// [`ProgressBar::label`]) whose value is the percentage ("40%"), or none while it has no
/// measure: a screen reader reads the value where it is, and nothing is announced.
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
    /// What accessibility services call it, following what `label` reads; "Progress" by
    /// default. Say what it measures ("Upload").
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into().into_reader();
        self
    }
}

/// `v` clamped into 0..=1, NaN as 0.
fn clamp_share(v: f32) -> f32 {
    // `<= 0.0` holds for -0.0 too, which `clamp` keeps (and would read "-0%").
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
        // Stepped at SWEEP_FPS (SLOW_SWEEP_FPS while power saving): equal steps per sweep.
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
                    // Measured: the sweep stops now, not a step later (a ticker's flag, which
                    // a paint may set).
                    clock.motion.stop();
                    let filled = w * clamp_share(v);
                    p.fill_rect(PaintRect::new(0.0, 0.0, filled, h), round, accent);
                }
                None => {
                    // Only the sweep moves; a measured bar asks for no frames.
                    clock.painted();
                    let segment = w * SEGMENT_SHARE;
                    let x = -segment + (w + segment) * clock.phase.get();
                    // The canvas clips to its box: the segment slides in and out at the ends.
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
