//! The slider: one thumb on a horizontal track, for a value between two ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    Adjust, Axis, BuildCx, Dimension, Edges, ElementId, EnabledValue, LayoutFrame, LayoutStyle,
    Memo, Offsets, PanEvent, PanPhase, Position, RangeValue, Role, Semantics, Signal, Transform,
    View, Visual, memo, signal, untrack,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden};
use crate::focus_ring::focus_ring;
use crate::hover::Hover;
use crate::look::{ThemeSource, theme_source};

mod track;

use track::{ThumbState, overhang, paint_thumb, paint_track, travel};

/// A disabled slider's opacity, as a disabled switch's.
const DISABLED_OPACITY: f32 = 0.45;

/// How many key or service steps cross the range of a slider with no step: one step is a
/// twentieth of it, the common seek bar default.
const KEY_STEPS_PER_RANGE: f32 = 20.0;

/// How many page keys cross the range, as core's Page Up and Page Down move a tenth of it.
const PAGES_PER_RANGE: f32 = 10.0;

/// The panic message of [`Slider::range`] given ends that are not finite, a min not below its
/// max, or ends so far apart that `max - min` is not finite.
pub(crate) const BAD_RANGE: &str =
    "slider range needs finite ends with min below max and a finite length";

/// The panic message of [`Slider::step`] given a step that is not finite or not above 0.
pub(crate) const BAD_STEP: &str = "slider step needs a finite step above 0";

type Reader<T> = Rc<dyn Fn() -> T>;

/// An app's handler of a value, shared by the paths that call it.
type ValueHandler = Rc<RefCell<Box<dyn FnMut(f32)>>>;

/// A slider: see [`slider`].
#[must_use]
pub struct Slider {
    label: Reader<String>,
    value: Option<Reader<f32>>,
    on_change: Option<Box<dyn FnMut(f32)>>,
    on_change_end: Option<Box<dyn FnMut(f32)>>,
    scale: Scale,
    value_text: Option<Rc<dyn Fn(f32) -> String>>,
    enabled: Option<EnabledValue>,
}

/// A slider named `label`: a thumb on a horizontal track, as wide as its parent gives it (a
/// column stretches it), for a value from 0 to 1, or between the ends of [`Slider::range`]. The
/// track up to the thumb is `ControlAccent`; the look's [`SliderStyle`](crate::SliderStyle) sizes
/// and colours the rest. The slider draws no text: `label` is its name for accessibility
/// services, and an app that shows a caption or the value writes its own text.
///
/// It keeps no value of its own: [`Slider::value`] gives it, and [`Slider::on_change`] is where
/// the app writes the new one. Without `on_change` it is disabled.
///
/// - **Touch.** A tap on the track moves the value there; a drag that starts sideways moves it
///   with the finger, and a drag that starts more up or down than sideways is left to the scroll
///   view around it. The point is clamped to the track's ends first. The thumb grows while it is
///   pressed or dragged, and a pointer over the slider shows a halo around it.
/// - **Keys**, while it has the focus (it is a Tab stop): Right and Up move one step up, Left and
///   Down one step down, Home and End go to the ends, and Page Up and Page Down move a tenth of
///   the range. A step is [`Slider::step`], or a twentieth of the range without one.
/// - **Accessibility services** read one slider named by `label`, with its value as
///   [`Slider::value_text`] says it and its range and step as numbers, and may increment,
///   decrement and set it. Enter, Space and a service's click do nothing.
///
/// Every new value is clamped into the range and snapped to the step before
/// [`Slider::on_change`] sees it.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::slider;
///
/// fn app() -> impl View {
///     let volume = signal(40.0_f32);
///     slider("Volume")
///         .range(0.0, 100.0)
///         .step(1.0)
///         .value(move || volume.get())
///         .value_text(|v| format!("{v:.0} percent"))
///         .on_change(move |v| volume.set(v))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn slider(label: impl Into<TextValue>) -> Slider {
    Slider {
        label: label.into().into_reader(),
        value: None,
        on_change: None,
        on_change_end: None,
        scale: Scale {
            min: 0.0,
            max: 1.0,
            step: None,
        },
        value_text: None,
        enabled: None,
    }
}

impl Slider {
    /// The value, following what `f` reads. It is clamped into the range and snapped to the
    /// step; a value that is not finite reads as the minimum. At the minimum without it.
    pub fn value(mut self, f: impl Fn() -> f32 + 'static) -> Self {
        self.value = Some(Rc::new(f));
        self
    }

    /// Called with each new value while the value moves: by a drag (once for each snapped value
    /// it reaches, not for each move), a tap, a key or a service. The app writes the value here.
    pub fn on_change(mut self, f: impl FnMut(f32) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// Called once when a move ends, with the last value [`Slider::on_change`] was given (or the
    /// value as it was, for a move that changed nothing): at the release or the cancel of a drag,
    /// after a tap, and after each key and each service action. A drag the slider is disabled
    /// during stops with no call. For work that waits for the value to settle, such as saving
    /// it.
    pub fn on_change_end(mut self, f: impl FnMut(f32) + 'static) -> Self {
        self.on_change_end = Some(Box::new(f));
        self
    }

    /// The ends of the value: `min` to `max`. 0 to 1 without it.
    ///
    /// # Panics
    ///
    /// When either end is not finite, `min` is not below `max`, or `max - min` is too large for
    /// an `f32`.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        assert!(
            min.is_finite() && max.is_finite() && min < max && (max - min).is_finite(),
            "{BAD_RANGE}"
        );
        self.scale.min = min;
        self.scale.max = max;
        self
    }

    /// Snaps every value to `min + k * step` for a whole `k`, or to the maximum where that is
    /// nearer; a key or a service moves it one step. Continuous without it.
    ///
    /// # Panics
    ///
    /// When `step` is not finite or not above 0.
    pub fn step(mut self, step: f32) -> Self {
        assert!(step.is_finite() && step > 0.0, "{BAD_STEP}");
        self.scale.step = Some(step);
        self
    }

    /// What accessibility services say for the value: `f` of the value. A whole percent of the
    /// range without it ("40%").
    pub fn value_text(mut self, f: impl Fn(f32) -> String + 'static) -> Self {
        self.value_text = Some(Rc::new(f));
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_change`](Slider::on_change). As [`Button::enabled`](crate::Button::enabled): while
    /// it is false a touch, the keys and a service do nothing, and the slider is drawn at 45 %
    /// opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

/// The ends and the step of a slider's value, and the rules that put a value in them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    min: f32,
    max: f32,
    step: Option<f32>,
}

impl Scale {
    /// `v` as the slider holds it: the minimum when it is not finite, else clamped and snapped.
    fn settle(self, v: f32) -> f32 {
        if !v.is_finite() {
            return self.min;
        }
        self.snap(self.clamp(v))
    }

    /// `v` (finite) inside the range, with no snap.
    fn clamp(self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }

    /// `v` (inside the range) on the nearest of the steps and the maximum.
    fn snap(self, v: f32) -> f32 {
        let Some(step) = self.step else {
            return v;
        };
        let on_grid = (self.min + self.nearest_step(v, step) * step).min(self.max);
        if (self.max - v).abs() < (on_grid - v).abs() {
            self.max
        } else {
            on_grid
        }
    }

    /// One key or service step: the step, or a twentieth of the range.
    fn key_step(self) -> f32 {
        self.step
            .unwrap_or((self.max - self.min) / KEY_STEPS_PER_RANGE)
    }

    /// The value one step above `current`: the next of the steps, or the maximum past the last.
    fn next_up(self, current: f32) -> f32 {
        let Some(step) = self.step else {
            return self.settle(current + self.key_step());
        };
        let k = self.nearest_step(current, step);
        let here = self.min + k * step;
        let next = if here > current {
            here
        } else {
            self.min + (k + 1.0) * step
        };
        self.clamp(next)
    }

    /// The value one step below `current`: the step before it, so the maximum, when it is not on
    /// a step, goes down to the last step.
    fn next_down(self, current: f32) -> f32 {
        let Some(step) = self.step else {
            return self.settle(current - self.key_step());
        };
        let k = self.nearest_step(current, step);
        let here = self.min + k * step;
        let next = if here < current {
            here
        } else {
            self.min + (k - 1.0) * step
        };
        self.clamp(next)
    }

    /// The number of the step nearest to `v`, counted from the minimum. A value on a step gives
    /// that step's number however fine the step is, since the value was made from it.
    fn nearest_step(self, v: f32, step: f32) -> f32 {
        ((v - self.min) / step).round()
    }

    /// The value at `fraction` of the range, clamped to 0 to 1 first.
    fn at_fraction(self, fraction: f32) -> f32 {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.settle(self.min + fraction * (self.max - self.min))
    }

    /// Where `v` sits in the range, from 0 to 1.
    fn fraction(self, v: f32) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// The value `request` asks for from `current`. A `Set` a page or more away that snaps back
    /// to `current` (a page key on a slider whose step is wider than a page) moves one step toward
    /// what it asked, so every key moves the value while there is room; a nearer `Set` (a
    /// service's value inside half a step) snaps. Where a page is smaller than the gap between
    /// `f32` values, core asks for `current` itself, and a page key moves nothing.
    fn adjust(self, current: f32, request: Adjust) -> f32 {
        match request {
            Adjust::Increment => self.next_up(current),
            Adjust::Decrement => self.next_down(current),
            Adjust::Set(asked) => {
                let next = self.settle(asked);
                let page = (self.max - self.min) / PAGES_PER_RANGE;
                // Compared with the sums core makes for a page key, so a page's rounding is the
                // same on both sides. The direction is checked too: on ends so large that a
                // page is lost in the sum, `current` is a page away from itself.
                if next != current {
                    next
                } else if asked > current && asked >= current + page {
                    self.next_up(current)
                } else if asked < current && asked <= current - page {
                    self.next_down(current)
                } else {
                    current
                }
            }
            // A request added later moves nothing.
            _ => current,
        }
    }

    /// The range as the tree gives it, with the step a key moves.
    fn range_value(self, v: f32) -> RangeValue {
        RangeValue::new(v, self.min, self.max).with_step(self.key_step())
    }

    /// A whole percent of the range: what services say without a `value_text`.
    fn percent(self, v: f32) -> String {
        format!("{}%", (self.fraction(v) * 100.0).round())
    }
}

/// What the drawing, the input and the node of one slider share.
#[derive(Clone)]
struct Shared {
    scale: Scale,
    /// The value as the slider holds it (clamped and snapped): a memo, so a value that snaps to
    /// the same step reruns nothing.
    value: Memo<f32>,
    on_change: Option<ValueHandler>,
    on_change_end: Option<ValueHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
    frame: Signal<LayoutFrame>,
    pressed: Signal<bool>,
    dragging: Signal<bool>,
    hover: Hover,
    /// The last value reported in this move, so a drag reports each snapped value once.
    last: Rc<Cell<f32>>,
}

impl Shared {
    fn is_usable(&self) -> bool {
        self.on_change.is_some() && self.enabled.is_none_or(EnabledValue::get)
    }

    fn is_usable_untracked(&self) -> bool {
        untrack(|| self.is_usable())
    }

    fn opacity(&self) -> f32 {
        if self.is_usable() {
            1.0
        } else {
            DISABLED_OPACITY
        }
    }

    /// Starts a move from the value as it is now.
    fn begin(&self) {
        self.last.set(self.value.get_untracked());
    }

    /// Reports `next` to `on_change` when it differs from the last value reported.
    fn report(&self, next: f32) {
        if next == self.last.get() {
            return;
        }
        self.last.set(next);
        if let Some(f) = &self.on_change {
            (f.borrow_mut())(next);
        }
    }

    /// Ends a move: `on_change_end` with the last value reported.
    fn end(&self) {
        if let Some(f) = &self.on_change_end {
            (f.borrow_mut())(self.last.get());
        }
    }

    /// The value under `x`, in the slider's local dp: the thumb's centre travels from half a
    /// thumb in from the start to half a thumb in from the end, and a point past either is the end.
    fn value_at(&self, x: f32) -> f32 {
        let width = self.frame.get_untracked().w;
        let style = untrack(|| self.source.get()).controls.slider;
        let travel = travel(&style, width);
        if travel <= 0.0 {
            return self.scale.min;
        }
        self.scale
            .at_fraction((x - style.thumb_width / 2.0) / travel)
    }
}

impl View for Slider {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Slider {
            label,
            value,
            on_change,
            on_change_end,
            scale,
            value_text,
            enabled,
        } = self;
        let root = cx.element();
        let read = value.unwrap_or_else(|| Rc::new(move || scale.min));
        let shared = Shared {
            scale,
            value: memo(move || scale.settle(read())),
            on_change: on_change.map(|f| Rc::new(RefCell::new(f))),
            on_change_end: on_change_end.map(|f| Rc::new(RefCell::new(f))),
            enabled,
            source: theme_source(cx),
            frame: cx.frame_signal(root),
            pressed: signal(false),
            dragging: signal(false),
            hover: Hover::new(),
            last: Rc::new(Cell::new(scale.min)),
        };
        let track = build_track(cx, &shared);
        let thumb = build_thumb(cx, &shared);
        let input = build_input(cx, &shared);
        cx.set_children(root, &[track, thumb, input]);
        bind_root_look(cx, root, &shared);
        wire_adjust(cx, root, &shared);
        bind_node(cx, root, &shared, label, value_text);
        root
    }
}

/// The canvas that draws the track. It only draws (its box must not take touches) and reads the
/// value in its paint, so a move or a look change rebuilds nothing.
fn build_track(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let sh = shared.clone();
    let canvas = cx.canvas(fill_parent(), move |p| {
        paint_track(p, &sh.source.get(), sh.scale.fraction(sh.value.get()));
    });
    cx.set_pass_through(canvas, true);
    canvas
}

/// The canvas that draws the thumb with its halo and its shadow. A canvas shows nothing past its
/// own box, and the halo, the shadow and a pressed thumb reach past the slider's, so this box is
/// the thumb with room for them on every side. It sits at the top start corner of a holder that
/// fills the slider, and the holder's translation moves it (a transform moves an element's
/// children, not the element), since the thumb at either end needs a place past the slider's
/// edge, which no inset gives. Returns the holder.
fn build_thumb(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let sh = shared.clone();
    let canvas = cx.canvas(LayoutStyle::default(), move |p| {
        let theme = sh.source.get();
        // A slider that takes no input shows neither a press nor a hover.
        let usable = sh.is_usable();
        let state = ThumbState {
            pressed: usable && (sh.pressed.get() || sh.dragging.get()),
            hover: sh.hover.strength(usable),
        };
        paint_thumb(p, &theme, state);
    });
    cx.set_pass_through(canvas, true);
    let source = shared.source;
    cx.bind_layout(canvas, move || {
        let style = source.get().controls.slider;
        let room = 2.0 * overhang(&style);
        LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(0.0),
                start: Some(0.0),
                ..Offsets::default()
            },
            width: Dimension::Dp(style.thumb_width + room),
            height: Dimension::Dp(style.thumb_height + room),
            ..LayoutStyle::default()
        }
    });
    let holder = cx.element();
    cx.bind_layout(holder, fill_parent);
    cx.set_pass_through(holder, true);
    cx.set_children(holder, &[canvas]);
    let sh = shared.clone();
    cx.bind_transform(holder, move || {
        let controls = sh.source.get().controls;
        let style = controls.slider;
        let room = overhang(&style);
        let height = slider_height(controls.min_target, style.height);
        let along = sh.scale.fraction(sh.value.get()) * travel(&style, sh.frame.get().w);
        Transform::translate(along - room, (height - style.thumb_height) / 2.0 - room)
    });
    holder
}

/// The box that takes the touches: the slider's own box with a hit outset that makes the look's
/// smallest target around the thumb at either end, and around a track drawn shorter than the
/// target. Hidden from services: the slider's node says everything, and its tap is not a click.
fn build_input(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let input = cx.element();
    cx.bind_layout(input, fill_parent);
    cx.bind_semantics(input, hidden);
    if let Some(value) = shared.enabled {
        cx.bind_enabled(input, value);
    }
    let pressed = shared.pressed;
    cx.on_press_change(input, move |down| pressed.set(down));
    let shown = shared.clone();
    shared
        .hover
        .follow_while(cx, input, move || shown.is_usable());
    let source = shared.source;
    cx.bind_hit_outset(input, move || reach(source));
    let sh = shared.clone();
    cx.on_tap_at(input, move |x, _| {
        if !sh.is_usable_untracked() {
            return;
        }
        sh.begin();
        sh.report(sh.value_at(x));
        sh.end();
    });
    let sh = shared.clone();
    // Horizontal: core's axis rule leaves a drag that starts more vertical than sideways to the
    // scroll view around the slider.
    cx.on_pan(input, Axis::Horizontal, move |e| drag(&sh, e));
    input
}

/// How far the touch area reaches past the slider's box: up to the look's smallest target around
/// the thumb at either end, and above and below a slider drawn shorter than the target.
fn reach(source: ThemeSource) -> Edges {
    let controls = source.get().controls;
    let style = controls.slider;
    let drawn = slider_height(controls.min_target, style.height);
    let side = ((controls.min_target - style.thumb_width) / 2.0).max(0.0);
    let above = ((controls.min_target - drawn) / 2.0).max(0.0);
    Edges {
        top: above,
        bottom: above,
        start: side,
        end: side,
    }
}

/// The height a slider draws at: the style's, or the smallest target for a style of 0.
fn slider_height(min_target: f32, style_height: f32) -> f32 {
    if style_height > 0.0 {
        style_height
    } else {
        min_target
    }
}

/// One step of a drag: the value follows the finger from the start, the press look holds until
/// the release, and the release or a cancel ends the move. A drag that started while the slider
/// took no input does nothing to its end, and one the slider is disabled during stops there.
fn drag(shared: &Shared, e: PanEvent) {
    match e.phase {
        PanPhase::Start => {
            if !shared.is_usable_untracked() {
                return;
            }
            shared.dragging.set(true);
            shared.begin();
            shared.report(shared.value_at(e.x));
        }
        // A slider disabled during the drag stops it: no more values and no end.
        _ if shared.dragging.get_untracked() && !shared.is_usable_untracked() => {
            shared.dragging.set(false);
        }
        PanPhase::Update if shared.dragging.get_untracked() => {
            shared.report(shared.value_at(e.x));
        }
        PanPhase::End if shared.dragging.get_untracked() => {
            shared.report(shared.value_at(e.x));
            shared.dragging.set(false);
            shared.end();
        }
        PanPhase::Cancel if shared.dragging.get_untracked() => {
            shared.dragging.set(false);
            shared.end();
        }
        _ => {}
    }
}

/// The keys and a service's actions: each moves the value as the scale says and ends the move.
/// Core reaches `on_adjust` only while the node is enabled and has its range.
fn wire_adjust(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    if let Some(value) = shared.enabled {
        cx.bind_enabled(root, value);
    }
    let sh = shared.clone();
    cx.on_adjust(root, move |request| {
        if !sh.is_usable_untracked() {
            return;
        }
        sh.begin();
        sh.report(sh.scale.adjust(sh.last.get(), request));
        sh.end();
    });
}

/// The slider's height and its smallest width, the focus ring and the opacity of a disabled
/// slider.
fn bind_root_look(cx: &mut BuildCx, root: ElementId, shared: &Shared) {
    let source = shared.source;
    cx.bind_layout(root, move || {
        let controls = source.get().controls;
        LayoutStyle {
            height: Dimension::Dp(slider_height(controls.min_target, controls.slider.height)),
            min_width: Dimension::Dp(controls.min_target),
            ..LayoutStyle::default()
        }
    });
    let sh = shared.clone();
    cx.bind_visual(root, move || {
        let theme = sh.source.get();
        let visual = Visual::default()
            .radii([theme.radius.s; 4])
            .opacity(sh.opacity());
        focus_ring(visual, &theme, theme.colors.surface)
    });
}

/// The one node services read: a slider named by the label, with the spoken value, the range and
/// the key step.
fn bind_node(
    cx: &mut BuildCx,
    root: ElementId,
    shared: &Shared,
    label: Reader<String>,
    value_text: Option<Rc<dyn Fn(f32) -> String>>,
) {
    let sh = shared.clone();
    cx.bind_semantics(root, move || {
        let v = sh.value.get();
        let spoken = match &value_text {
            Some(f) => f(v),
            None => sh.scale.percent(v),
        };
        Semantics {
            role: Role::Slider,
            label: Some(label()),
            value: Some(spoken),
            range: Some(sh.scale.range_value(v)),
            disabled: !sh.is_usable(),
            ..Semantics::default()
        }
    });
}
