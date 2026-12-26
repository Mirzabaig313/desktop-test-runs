//! The switch and the switch row: an on and off control that slides a knob along a track.
//! [`switch`] is the control alone, [`switch_row`] a list row with a title, an optional subtitle
//! and the control at its end.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Align, Animated, BuildCx, Dimension, Direction, Easing, Edges, ElementId, EnabledValue,
    LayoutStyle, PaintRect, Painter, Role, Semantics, Signal, SpringConfig, Tween, View, Visual,
    effect, memo, signal, spring, tween,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden};
use crate::controls::ToggleShape;
use crate::focus_ring::{focus_ring, hugging_focus_ring};
use crate::hover::{Hover, blended};
use crate::look::{ThemeSource, theme_source};
use crate::theme::{ColorRole, SPACE, Theme, TypeRole};
use crate::toggle_box::{BoxState, box_visual, draw_check};

/// A disabled control's opacity, track and knob together; a disabled row dims its text too.
const DISABLED_OPACITY: f32 = 0.45;

/// The spring that slides the knob: damping 0.85, and a stiffness that brings it to rest in about
/// 220 ms by the animation clock's own measure of rest.
const SLIDE: SpringConfig = SpringConfig::new(900.0, 0.85);

/// The slide while the user asked for less motion: 120 ms, no overshoot.
const REDUCED_SLIDE: Tween = Tween::new(120, Easing::EaseOut);

/// The weight of a row's title.
const TITLE_WEIGHT: u16 = 500;

type Reader<T> = Rc<dyn Fn() -> T>;

/// The app's change handler, shared by the parts that can toggle.
type ChangeHandler = Rc<RefCell<Box<dyn FnMut(bool)>>>;

/// What the options of a [`Switch`] and a [`SwitchRow`] hold.
struct Options {
    toggled: Reader<bool>,
    on_change: Option<Box<dyn FnMut(bool)>>,
    enabled: Option<EnabledValue>,
}

impl Options {
    fn new() -> Self {
        Options {
            toggled: Rc::new(|| false),
            on_change: None,
            enabled: None,
        }
    }
}

/// A switch: see [`switch`].
#[must_use]
pub struct Switch {
    label: Reader<String>,
    options: Options,
}

/// An on and off control: a track with a knob that slides to the end while it is on (a spring,
/// or 120 ms without overshoot while
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true). The look sizes it
/// ([`SwitchStyle`](crate::SwitchStyle)), and a look whose
/// [`toggle_shape`](crate::Controls::toggle_shape) is [`ToggleShape::Checkbox`] draws a box with
/// a check in its place, which appears at once.
///
/// It keeps no state of its own: [`Switch::toggled`] gives the value and [`Switch::on_change`] is
/// where the app writes the new one. Without `on_change` it is disabled.
///
/// To accessibility services it is one switch named by `label`, on or off. It is a Tab stop, and
/// Space and Enter toggle it. A control smaller than the look's smallest target is tapped over
/// that target.
pub fn switch(label: impl Into<TextValue>) -> Switch {
    Switch {
        label: label.into().into_reader(),
        options: Options::new(),
    }
}

impl Switch {
    /// Whether the switch is on, following what `f` reads. Off without it.
    pub fn toggled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.options.toggled = Rc::new(f);
        self
    }

    /// Called with the new value when the switch is tapped, clicked by a screen reader, or
    /// activated with Enter or Space.
    pub fn on_change(mut self, f: impl FnMut(bool) + 'static) -> Self {
        self.options.on_change = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true; always enabled without it, given an
    /// [`on_change`](Switch::enabled). As [`Button::enabled`](crate::Button::enabled): while it
    /// is false a touch, Enter and Space and an accessibility click do nothing, and the switch is
    /// drawn at 45 % opacity.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.options.enabled = Some(enabled.into());
        self
    }
}

/// A switch row: see [`switch_row`].
#[must_use]
pub struct SwitchRow {
    title: Reader<String>,
    subtitle: Option<Reader<String>>,
    options: Options,
}

/// A row of the list's height with a title, an optional subtitle and a switch at its end. The
/// whole row is the control: a tap anywhere on it toggles, and it has one focus stop and one
/// accessibility node. Alone it draws flat, with no fill and no line, as on a card; the pressed
/// row takes the look's `FillPressed`.
///
/// To accessibility services it is one switch named by the title and on or off, with the
/// subtitle as its value (read after the name). The row grows with its text at a large font
/// scale. It keeps no state of its own, as [`switch`] keeps none.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::switch_row;
///
/// fn app() -> impl View {
///     let wifi_only = signal(true);
///     switch_row("Wi-Fi only")
///         .subtitle("Sync on Wi-Fi and never on mobile data")
///         .toggled(move || wifi_only.get())
///         .on_change(move |on| wifi_only.set(on))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn switch_row(title: impl Into<TextValue>) -> SwitchRow {
    SwitchRow {
        title: title.into().into_reader(),
        subtitle: None,
        options: Options::new(),
    }
}

impl SwitchRow {
    /// A second line under the title, in the muted caption type.
    pub fn subtitle(mut self, subtitle: impl Into<TextValue>) -> Self {
        self.subtitle = Some(subtitle.into().into_reader());
        self
    }

    /// Whether the switch is on, as [`Switch::toggled`].
    pub fn toggled(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.options.toggled = Rc::new(f);
        self
    }

    /// Called with the new value, as [`Switch::on_change`].
    pub fn on_change(mut self, f: impl FnMut(bool) + 'static) -> Self {
        self.options.on_change = Some(Box::new(f));
        self
    }

    /// Enabled while `enabled` reads true, as [`Switch::enabled`]; the whole row is drawn at 45 %
    /// opacity while it is false.
    pub fn enabled(mut self, enabled: impl Into<EnabledValue>) -> Self {
        self.options.enabled = Some(enabled.into());
        self
    }
}

/// What the track, the knob and the input of one control share.
#[derive(Clone)]
struct Shared {
    toggled: Reader<bool>,
    on_change: Option<ChangeHandler>,
    enabled: Option<EnabledValue>,
    source: ThemeSource,
    pressed: Signal<bool>,
    hover: Hover,
    /// The control is a row: the row shows the pointer, not its track.
    in_row: bool,
}

impl Shared {
    fn new(cx: &mut BuildCx, options: Options, in_row: bool) -> Self {
        Shared {
            toggled: options.toggled,
            on_change: options.on_change.map(|f| Rc::new(RefCell::new(f))),
            enabled: options.enabled,
            source: theme_source(cx),
            pressed: signal(false),
            hover: Hover::new(),
            in_row,
        }
    }

    fn is_usable(&self) -> bool {
        self.on_change.is_some() && self.enabled.is_none_or(EnabledValue::get)
    }

    /// Whether the pointer shows on the control: an on track keeps its fill.
    fn shows_hover(&self) -> bool {
        self.is_usable() && (self.in_row || !(self.toggled)())
    }

    fn opacity(&self) -> f32 {
        if self.is_usable() {
            1.0
        } else {
            DISABLED_OPACITY
        }
    }
}

impl View for Switch {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Switch { label, options } = self;
        let shared = Shared::new(cx, options, false);
        let track = build_track(cx, &shared, true);
        bind_target_reach(cx, track, shared.source);
        wire_input(cx, track, &shared);
        let usable = shared.clone();
        cx.bind_semantics(track, move || Semantics {
            role: Role::Switch,
            label: Some(label()),
            toggled: Some((usable.toggled)()),
            disabled: !usable.is_usable(),
            ..Semantics::default()
        });
        track
    }
}

impl View for SwitchRow {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let SwitchRow {
            title,
            subtitle,
            options,
        } = self;
        let shared = Shared::new(cx, options, true);
        let root = cx.element();
        let words = build_words(cx, &shared, &title, subtitle.as_ref());
        let track = build_track(cx, &shared, false);
        cx.bind_semantics(track, hidden);
        cx.set_children(root, &[words, track]);
        bind_row_look(cx, root, &shared, subtitle.is_some());
        wire_input(cx, root, &shared);
        let usable = shared.clone();
        cx.bind_semantics(root, move || Semantics {
            role: Role::Switch,
            label: Some(title()),
            value: subtitle.as_ref().map(|read| read()),
            toggled: Some((usable.toggled)()),
            disabled: !usable.is_usable(),
            ..Semantics::default()
        });
        root
    }
}

/// The tap that toggles `e`, its press and hover states, and the gate of the enabled value. A
/// control without an `on_change` has no tap and neither state, so it is no focus stop and never
/// looks pressed or hovered.
fn wire_input(cx: &mut BuildCx, e: ElementId, shared: &Shared) {
    if let Some(value) = shared.enabled {
        cx.bind_enabled(e, value);
    }
    let Some(on_change) = shared.on_change.clone() else {
        return;
    };
    let pressed = shared.pressed;
    cx.on_press_change(e, move |down| pressed.set(down));
    let shown = shared.clone();
    shared
        .hover
        .follow_while(cx, e, move || shown.shows_hover());
    let toggled = Rc::clone(&shared.toggled);
    cx.on_tap(e, move || {
        let next = !toggled();
        (on_change.borrow_mut())(next);
    });
}

/// The track: the box the look sizes, its fill and focus ring, and the canvas that draws the knob
/// or the check over it. `alone` is whether it is the whole control, so it dims itself while
/// disabled; in a row the row does.
fn build_track(cx: &mut BuildCx, shared: &Shared, alone: bool) -> ElementId {
    let track = cx.element();
    let mark = build_mark(cx, shared);
    cx.set_children(track, &[mark]);
    let source = shared.source;
    cx.bind_layout(track, move || {
        let style = source.get().controls.switch;
        LayoutStyle {
            width: Dimension::Dp(style.track_width),
            height: Dimension::Dp(style.track_height),
            shrink: 0.0,
            ..LayoutStyle::default()
        }
    });
    let shared = shared.clone();
    cx.bind_visual(track, move || track_visual(&shared, alone));
    track
}

/// The track's or the box's look: the fill by state, the shape's corners, the focus ring and the
/// opacity. Under the pointer an off track goes to `SwitchOffHover`; an on one keeps its fill, as
/// no role holds a hover step of `SwitchOn`. In a row the row shows the hover, not the track.
fn track_visual(shared: &Shared, alone: bool) -> Visual {
    let theme = shared.source.get();
    let (c, controls) = (theme.colors, theme.controls);
    let on = (shared.toggled)();
    let visual = Visual::default().opacity(if alone { shared.opacity() } else { 1.0 });
    let visual = focus_ring(visual, &theme, c.surface);
    let hover = shared.hover.strength(alone && shared.shows_hover());
    if controls.toggle_shape == ToggleShape::Checkbox {
        let state = BoxState {
            filled: on,
            pressed: shared.pressed.get(),
            hover,
        };
        return box_visual(visual, &c, state);
    }
    let fill = if on {
        Some(c.switch_on)
    } else {
        blended(Some(c.switch_off), c.switch_off_hover, hover)
    };
    visual
        .background(fill)
        .radii([controls.switch.track_height / 2.0; 4])
}

/// The tap area: the track reaches the look's smallest target through a hit outset, on the sides
/// where it is smaller. The accessibility bounds and the ring stay the drawn track.
fn bind_target_reach(cx: &mut BuildCx, track: ElementId, source: ThemeSource) {
    cx.bind_hit_outset(track, move || {
        let controls = source.get().controls;
        let reach = |side: f32| ((controls.min_target - side) / 2.0).max(0.0);
        let (across, down) = (
            reach(controls.switch.track_width),
            reach(controls.switch.track_height),
        );
        Edges {
            top: down,
            bottom: down,
            start: across,
            end: across,
        }
    });
}

/// The knob's position along the track, 0 to 1: a spring, or a 120 ms tween while reduce motion
/// is on. The one not in use follows its target at once, so it asks for no frames.
#[derive(Clone, Copy)]
struct Slide {
    spring: Animated,
    tween: Animated,
    reduce_motion: Signal<bool>,
}

impl Slide {
    fn new(cx: &BuildCx, source: ThemeSource, toggled: &Reader<bool>) -> Self {
        let target = {
            let toggled = Rc::clone(toggled);
            Rc::new(move || if toggled() { 1.0 } else { 0.0 })
        };
        let (for_spring, for_tween, follow) =
            (Rc::clone(&target), Rc::clone(&target), Rc::clone(&target));
        let slide = Slide {
            spring: spring(move || for_spring(), SLIDE),
            tween: tween(move || for_tween(), REDUCED_SLIDE),
            reduce_motion: cx.env().reduce_motion,
        };
        // A memo, so a change of colours or density does not run the effect again.
        let shape = memo(move || source.get().controls.toggle_shape);
        effect(move || {
            follow();
            // A checkbox shows no slide, so neither animation runs for it.
            let boxed = shape.get() == ToggleShape::Checkbox;
            let reduced = slide.reduce_motion.get();
            if reduced || boxed {
                slide.spring.snap_to_target();
            }
            if !reduced || boxed {
                slide.tween.snap_to_target();
            }
        });
        slide
    }

    fn at(&self) -> f32 {
        if self.reduce_motion.get() {
            self.tween.get()
        } else {
            self.spring.get()
        }
    }
}

/// The canvas over the track that draws the knob, or the check of a checkbox. It only draws: its
/// box must not take the touches the track's hit area reaches. It reads the state in its paint,
/// so neither a toggle nor a look change rebuilds anything, and a settled knob asks for no frame.
fn build_mark(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let slide = Slide::new(cx, shared.source, &shared.toggled);
    let (source, toggled, pressed) = (shared.source, Rc::clone(&shared.toggled), shared.pressed);
    let canvas = cx.canvas(fill_parent(), move |p| {
        let theme = source.get();
        if theme.controls.toggle_shape == ToggleShape::Checkbox {
            if toggled() {
                draw_check(p, &theme);
            }
        } else {
            draw_knob(p, &theme, slide.at(), pressed.get(), toggled());
        }
    });
    cx.set_pass_through(canvas, true);
    canvas
}

/// The knob at `at` (0 off, 1 on): the shadow, then the fill, in the style's `on_knob_role` while
/// the switch is on (its track is then `SwitchOn`) and in `SwitchKnob` while it is off. While
/// pressed it is wider by the style's `press_widen`, toward where it is going: the edge it is
/// leaving stays.
fn draw_knob(p: &mut Painter<'_>, theme: &Theme, at: f32, pressed: bool, toggled: bool) {
    let style = theme.controls.switch;
    let (width, height) = p.size();
    let widen = if pressed { style.press_widen } else { 0.0 };
    let (off, on) = (
        style.knob_inset,
        width - style.knob_inset - style.knob_width,
    );
    let rect = PaintRect::new(
        off + (on - off) * at - widen * at,
        style.knob_inset,
        style.knob_width + widen,
        (height - 2.0 * style.knob_inset).max(0.0),
    );
    let radius = rect.h / 2.0;
    if style.knob_shadow.color.3 > 0 {
        p.shadow(rect, radius, style.knob_shadow);
    }
    let role = if toggled {
        style.on_knob_role
    } else {
        ColorRole::SwitchKnob
    };
    p.fill_rect(rect, [radius; 4], theme.colors.get(role));
}

/// The row's title and subtitle in a column that takes what the track leaves. Their semantics are
/// hidden: the row's node says them.
fn build_words(
    cx: &mut BuildCx,
    shared: &Shared,
    title: &Reader<String>,
    subtitle: Option<&Reader<String>>,
) -> ElementId {
    let words = cx.element();
    let mut lines = vec![word(cx, shared, title, TypeRole::Body, Some(TITLE_WEIGHT))];
    if let Some(subtitle) = subtitle {
        lines.push(word(cx, shared, subtitle, TypeRole::Caption, None));
    }
    cx.set_children(words, &lines);
    cx.bind_layout(words, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    words
}

/// One line of the row's text in `role`: the title in the text colour at `weight`, the subtitle
/// in the muted one.
fn word(
    cx: &mut BuildCx,
    shared: &Shared,
    read: &Reader<String>,
    role: TypeRole,
    weight: Option<u16>,
) -> ElementId {
    let (source, read) = (shared.source, Rc::clone(read));
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let mut style = theme.type_scale.get(role);
            if let Some(weight) = weight {
                style = style.with_weight(weight);
            }
            let color = if weight.is_some() {
                theme.colors.on_surface
            } else {
                theme.colors.on_surface_muted
            };
            (style.text_style(), color)
        },
    );
    cx.bind_semantics(text, hidden);
    text
}

/// The row's layout (the list's row height, padding at the sides, the track at the end), and its
/// look: no fill at rest, `Hover` under the pointer, `FillPressed` while pressed, the focus ring
/// hugging the row, and the opacity of a disabled control.
fn bind_row_look(cx: &mut BuildCx, root: ElementId, shared: &Shared, two_lines: bool) {
    let source = shared.source;
    cx.bind_layout(root, move || {
        let list = source.get().controls.list;
        let height = if two_lines {
            list.two_line_height
        } else {
            list.one_line_height
        };
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: list.leading_gap,
            padding: Edges {
                start: list.row_padding,
                end: list.row_padding,
                top: SPACE.xs,
                bottom: SPACE.xs,
            },
            min_height: Dimension::Dp(height),
            ..LayoutStyle::default()
        }
    });
    let shared = shared.clone();
    cx.bind_visual(root, move || {
        let theme = shared.source.get();
        let hover = shared.hover.strength(shared.shows_hover());
        let fill = if shared.pressed.get() {
            Some(theme.colors.fill_pressed)
        } else {
            blended(None, theme.colors.hover, hover)
        };
        let visual = Visual::default().background(fill).opacity(shared.opacity());
        hugging_focus_ring(visual, &theme)
    });
}
