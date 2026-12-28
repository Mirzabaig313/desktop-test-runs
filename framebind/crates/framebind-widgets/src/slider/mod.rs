//! The slider: a thumb on a horizontal track.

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

const DISABLED_OPACITY: f32 = 0.45;

/// How many key steps cross the range of a slider without a step.
const KEY_STEPS_PER_RANGE: f32 = 20.0;

/// The core's Page Up and Page Down move by a tenth of the range.
const PAGES_PER_RANGE: f32 = 10.0;

/// The panic message of [`Slider::range`].
pub(crate) const BAD_RANGE: &str =
    "slider range needs finite ends with min below max and a finite length";

/// The panic message of [`Slider::step`].
pub(crate) const BAD_STEP: &str = "slider step needs a finite step above 0";

type Reader<T> = Rc<dyn Fn() -> T>;

/// An app's handler, shared by the inputs that call it.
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

/// A slider for a value from 0 to 1, or between the ends of [`Slider::range`]. It is as wide as its
/// parent makes it and draws no text. `label` is its name for screen readers.
///
/// It keeps no state: [`Slider::value`] reads the app's value, and [`Slider::on_change`] writes it.
/// Without `on_change` it is disabled.
///
/// - **Touch:** a tap on the track or a sideways drag moves the value. A drag that starts up or
///   down scrolls the view around it.
/// - **Keys:** the arrows move by one [step](Slider::step), or by a twentieth of the range without
///   one. Page Up and Page Down move by a tenth, and Home and End go to the ends.
/// - **Screen readers** read the value as [`Slider::value_text`] gives it, and can change it.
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
    /// The value. It is clamped into the range and snapped to the step. A value that is not finite
    /// counts as the minimum, and so does leaving this out.
    pub fn value(mut self, f: impl Fn() -> f32 + 'static) -> Self {
        self.value = Some(Rc::new(f));
        self
    }

    /// Called with each new value, also during a drag. The value is within the range and on a step.
    pub fn on_change(mut self, f: impl FnMut(f32) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    /// Called once at the end of a drag, a tap or a key press, with the last value. Use it for work
    /// that should wait until the value settles, such as saving it. Not called for a drag during
    /// which the slider is disabled.
    pub fn on_change_end(mut self, f: impl FnMut(f32) + 'static) -> Self {
        self.on_change_end = Some(Box::new(f));
        self
    }

    /// The ends of the value. 0 to 1 by default.
    ///
    /// # Panics
    ///
    /// When an end is not finite, `min` is not below `max`, or `max - min` is not finite.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        assert!(
            min.is_finite() && max.is_finite() && min < max && (max - min).is_finite(),
            "{BAD_RANGE}"
        );
        self.scale.min = min;
        self.scale.max = max;
        self
    }

    /// Snaps the value to `min + k * step`, or to the maximum where that is nearer. Without it
    /// every value is possible.
    ///
    /// # Panics
    ///
    /// When `step` is not finite or not above 0.
    pub fn step(mut self, step: f32) -> Self {
        assert!(step.is_finite() && step > 0.0, "{BAD_STEP}");
        self.scale.step = Some(step);
        self
    }

    /// The value in words for screen readers. By default a percentage of the range, such as "40%".
    pub fn value_text(mut self, f: impl Fn(f32) -> String + 'static) -> Self {
        self.value_text = Some(Rc::new(f));
        self
    }

    /// Enabled while `enabled` reads true. A disabled slider ignores all input and is drawn at 45 %
    /// opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.enabled = Some(enabled.into());
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    min: f32,
    max: f32,
    step: Option<f32>,
}

impl Scale {
    /// Clamps and snaps. The minimum if `v` is not finite.
    fn settle(self, v: f32) -> f32 {
        if !v.is_finite() {
            return self.min;
        }
        self.snap(self.clamp(v))
    }

    fn clamp(self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }

    /// The nearest of the steps and the maximum.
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

    fn key_step(self) -> f32 {
        self.step
            .unwrap_or((self.max - self.min) / KEY_STEPS_PER_RANGE)
    }

    /// The next step, or the maximum past the last one.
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

    /// The step before. The maximum goes down to the last step if it is not on one.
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

    /// The number of the step nearest to `v`, counted from the minimum.
    fn nearest_step(self, v: f32, step: f32) -> f32 {
        ((v - self.min) / step).round()
    }

    /// `fraction` is clamped to 0 to 1.
    fn at_fraction(self, fraction: f32) -> f32 {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.settle(self.min + fraction * (self.max - self.min))
    }

    /// From 0 to 1.
    fn fraction(self, v: f32) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// The value after `request`. A page key on a slider whose steps are wider than a page would
    /// snap back to `current`, so it moves by one step instead.
    fn adjust(self, current: f32, request: Adjust) -> f32 {
        match request {
            Adjust::Increment => self.next_up(current),
            Adjust::Decrement => self.next_down(current),
            Adjust::Set(asked) => {
                let next = self.settle(asked);
                let page = (self.max - self.min) / PAGES_PER_RANGE;
                // The same sums as the core makes for a page key, so the rounding is the same. The
                // direction is checked too: on a huge range a page can be lost in the sum.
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
            // A request added later.
            _ => current,
        }
    }

    fn range_value(self, v: f32) -> RangeValue {
        RangeValue::new(v, self.min, self.max).with_step(self.key_step())
    }

    fn percent(self, v: f32) -> String {
        format!("{}%", (self.fraction(v) * 100.0).round())
    }
}

#[derive(Clone)]
struct Shared {
    scale: Scale,
    /// Clamped and snapped. A memo, so a value that snaps to the same step runs nothing.
    value: Memo<f32>,
    on_change: Option<ValueHandler>,
    on_change_end: Option<ValueHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
    frame: Signal<LayoutFrame>,
    pressed: Signal<bool>,
    dragging: Signal<bool>,
    hover: Hover,
    /// The last value reported in this move, so each value is reported once.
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

    fn begin(&self) {
        self.last.set(self.value.get_untracked());
    }

    fn report(&self, next: f32) {
        if next == self.last.get() {
            return;
        }
        self.last.set(next);
        if let Some(f) = &self.on_change {
            (f.borrow_mut())(next);
        }
    }

    fn end(&self) {
        if let Some(f) = &self.on_change_end {
            (f.borrow_mut())(self.last.get());
        }
    }

    /// The value under `x`, in the slider's local dp. The thumb's centre stays half a thumb away
    /// from both ends.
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

/// The canvas reads the value while it paints, so a move rebuilds nothing.
fn build_track(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let sh = shared.clone();
    let canvas = cx.canvas(fill_parent(), move |p| {
        paint_track(p, &sh.source.get(), sh.scale.fraction(sh.value.get()));
    });
    cx.set_pass_through(canvas, true);
    canvas
}

/// The thumb's canvas is larger than the thumb, since a canvas draws nothing outside its box and
/// the halo and the shadow need room. A transform on a holder around it moves it, because it has to
/// reach past the slider's edges. Returns the holder.
fn build_thumb(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let sh = shared.clone();
    let canvas = cx.canvas(LayoutStyle::default(), move |p| {
        let theme = sh.source.get();
        // An unusable slider shows neither a press nor a hover.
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

/// The box that takes the touches, over the look's smallest target around the thumb at either end.
/// Hidden from screen readers, as its tap is not a click.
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
    // A drag that starts more up or down than sideways goes to the scroll view around the slider.
    cx.on_pan(input, Axis::Horizontal, move |e| drag(&sh, e));
    input
}

/// How far the touch area reaches past the slider's box.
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

/// 0 in the style is the smallest target.
fn slider_height(min_target: f32, style_height: f32) -> f32 {
    if style_height > 0.0 {
        style_height
    } else {
        min_target
    }
}

/// A drag that began while the slider was disabled does nothing.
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
        // Disabled during the drag: no more values and no end.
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

/// The keys and a screen reader's changes. The core calls `on_adjust` only while the slider is
/// enabled.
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
