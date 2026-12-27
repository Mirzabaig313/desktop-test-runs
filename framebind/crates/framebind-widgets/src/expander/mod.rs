//! The expander: a disclosure row (a chevron and a title) over a body that shows while it is
//! open.

use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

use framebind_core::{
    Align, Animated, BuildCx, Dimension, Direction, Easing, Edges, ElementId, Key, KeyEvent,
    LayoutStyle, Modifiers, Painter, Role, Semantics, Signal, Tween, View, Visual, effect, signal,
    tween,
};

use crate::TextValue;
use crate::focus_ring::hugging_focus_ring;
use crate::hover::{Hover, blended};
use crate::look::{ThemeSource, theme_source};
use crate::show_when;
use crate::theme::{SPACE, TypeRole};

/// The chevron's box, a square of this side.
const CHEVRON_DP: f32 = 16.0;

/// The chevron's stroke.
const CHEVRON_STROKE_DP: f32 = 1.75;

/// How far each arm of the chevron reaches from its middle, along and across, as a share of
/// its box.
const CHEVRON_REACH: f32 = 0.15;

/// The chevron's quarter turn between closed (pointing right) and open (pointing down).
const TURN: Tween = Tween::new(150, Easing::EaseOut);

/// The weight of the title.
const TITLE_WEIGHT: u16 = 500;

/// Builds the body's slot, which holds the body while the given state reads open.
type BodyBuilder = Box<dyn FnOnce(&mut BuildCx, Signal<bool>) -> ElementId>;

/// An expander: see [`expander`].
#[must_use]
pub struct Expander {
    title: Rc<dyn Fn() -> String>,
    body: BodyBuilder,
    expanded: Option<Signal<bool>>,
}

/// A disclosure: a row with a chevron and `title`, and under it the view `body` returns, shown
/// while the expander is open. It starts closed. The body is built each time it opens and
/// disposed when it closes, as [`show_when`](crate::show_when) builds its child, so a closed
/// expander holds none of its elements; state that must outlive a close lives in a signal made
/// outside `body`. `body` runs untracked: a signal it reads does not rebuild it.
///
/// A tap or a click on the row, Enter and Space open and close it; with the row focused, Right
/// opens it and Left closes it. The chevron points right while closed and turns a quarter turn
/// down to open, over 150 ms, at once while
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true.
///
/// To accessibility services the row is one button named by `title`, with the
/// [expanded state](framebind_core::Semantics::expanded). No host exposes the state or the
/// expand and collapse actions; the row works through Click. It is a Tab stop. It keeps its own
/// state unless [`Expander::expanded`] gives it the app's.
pub fn expander<V: View + 'static>(
    title: impl Into<TextValue>,
    body: impl Fn() -> V + 'static,
) -> Expander {
    Expander {
        title: title.into().into_reader(),
        body: Box::new(move |cx, open| show_when(move || open.get(), body).build(cx)),
        expanded: None,
    }
}

impl Expander {
    /// Whether it is open, read from and written to `state`, the app's signal: the app can open
    /// or close it, and read what the user chose. Without it the expander keeps a state of its
    /// own, closed at start.
    pub fn expanded(mut self, state: Signal<bool>) -> Self {
        self.expanded = Some(state);
        self
    }
}

impl View for Expander {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Expander {
            title,
            body,
            expanded,
        } = self;
        let open = expanded.unwrap_or_else(|| signal(false));
        let source = theme_source(cx);
        let root = cx.element();
        let row = build_row(cx, source, open, &title);
        let slot = body(cx, open);
        cx.set_children(root, &[row, slot]);
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Column,
            ..LayoutStyle::default()
        });
        root
    }
}

/// The row: the chevron and the title, its look, the toggle on a tap, Enter and Space, and the
/// arrows' open and close.
fn build_row(
    cx: &mut BuildCx,
    source: ThemeSource,
    open: Signal<bool>,
    title: &Rc<dyn Fn() -> String>,
) -> ElementId {
    let row = cx.element();
    let chevron = build_chevron(cx, source, open);
    let words = build_title(cx, source, title);
    cx.set_children(row, &[chevron, words]);
    let (pressed, hover) = (signal(false), Hover::new());
    cx.on_press_change(row, move |down| pressed.set(down));
    hover.follow(cx, row);
    cx.on_tap(row, move || open.update(|o| *o = !*o));
    cx.on_key(row, move |event| arrow_key(event, open));
    bind_row_look(cx, row, source, pressed, hover);
    let title = Rc::clone(title);
    cx.bind_semantics(row, move || Semantics {
        role: Role::Button,
        label: Some(title()),
        expanded: Some(open.get()),
        ..Semantics::default()
    });
    row
}

/// Right opens a closed expander and Left closes an open one, with no modifier held. Any other
/// key, and an arrow toward the state it is in, goes on.
fn arrow_key(event: KeyEvent, open: Signal<bool>) -> bool {
    if event.modifiers != Modifiers::default() {
        return false;
    }
    let want = match event.key {
        Key::Right => true,
        Key::Left => false,
        _ => return false,
    };
    if open.get_untracked() == want {
        return false;
    }
    open.set(want);
    true
}

/// The title in the body type at the title weight; the row's node says it.
fn build_title(cx: &mut BuildCx, source: ThemeSource, title: &Rc<dyn Fn() -> String>) -> ElementId {
    let read = Rc::clone(title);
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let style = theme
                .type_scale
                .get(TypeRole::Body)
                .with_weight(TITLE_WEIGHT);
            (style.text_style(), theme.colors.on_surface)
        },
    );
    cx.bind_semantics(text, crate::containers::hidden);
    cx.bind_layout(text, || LayoutStyle {
        grow: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    text
}

/// The row's layout (the list's one-line height, at least the look's smallest target, its
/// padding and gap), and its look: no fill at
/// rest, `Hover` under the pointer, `FillPressed` while pressed, the focus ring hugging the row.
fn bind_row_look(
    cx: &mut BuildCx,
    row: ElementId,
    source: ThemeSource,
    pressed: Signal<bool>,
    hover: Hover,
) {
    cx.bind_layout(row, move || {
        let controls = source.get().controls;
        let list = controls.list;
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
            min_height: Dimension::Dp(list.one_line_height.max(controls.min_target)),
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(row, move || {
        let theme = source.get();
        let fill = if pressed.get() {
            Some(theme.colors.fill_pressed)
        } else {
            blended(None, theme.colors.hover, hover.strength(true))
        };
        hugging_focus_ring(Visual::default().background(fill), &theme)
    });
}

/// The chevron: a canvas that reads the turn in its paint, so a toggle rebuilds nothing and a
/// settled chevron asks for no frame.
fn build_chevron(cx: &mut BuildCx, source: ThemeSource, open: Signal<bool>) -> ElementId {
    let turn = Turn::new(cx, open);
    let canvas = cx.canvas(
        LayoutStyle {
            width: Dimension::Dp(CHEVRON_DP),
            height: Dimension::Dp(CHEVRON_DP),
            shrink: 0.0,
            ..LayoutStyle::default()
        },
        move |p| draw_chevron(p, turn.at(), source.get().colors.on_surface_muted),
    );
    cx.set_pass_through(canvas, true);
    canvas
}

/// The chevron's turn, 0 closed to 1 open: a tween, which snaps while reduce motion is on.
#[derive(Clone, Copy)]
struct Turn {
    tween: Animated,
}

impl Turn {
    fn new(cx: &BuildCx, open: Signal<bool>) -> Self {
        let turn = Turn {
            tween: tween(move || if open.get() { 1.0 } else { 0.0 }, TURN),
        };
        let reduce_motion = cx.env().reduce_motion;
        effect(move || {
            open.get();
            if reduce_motion.get() {
                turn.tween.snap_to_target();
            }
        });
        turn
    }

    fn at(self) -> f32 {
        self.tween.get()
    }
}

/// The chevron at `at` of its quarter turn: an arrowhead pointing right, turned clockwise
/// toward down as `at` goes to 1.
fn draw_chevron(p: &mut Painter<'_>, at: f32, color: framebind_core::Rgba) {
    let (width, height) = p.size();
    let (cx, cy) = (width / 2.0, height / 2.0);
    let reach = width.min(height) * CHEVRON_REACH;
    let (sin, cos) = (at * FRAC_PI_2).sin_cos();
    let turned = |(x, y): (f32, f32)| (cx + x * cos - y * sin, cy + x * sin + y * cos);
    let points = [
        turned((-reach, -2.0 * reach)),
        turned((reach, 0.0)),
        turned((-reach, 2.0 * reach)),
    ];
    p.polyline(&points, CHEVRON_STROKE_DP, color);
}

#[cfg(test)]
mod tests;
