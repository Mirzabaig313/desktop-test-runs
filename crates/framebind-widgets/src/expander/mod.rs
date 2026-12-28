//! The expander: a row with a chevron and a title over a body that shows while it is open.

use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

use framebind_core::{
    Align, Animated, BuildCx, Dimension, Direction, Easing, Edges, ElementId, Key, KeyEvent,
    LayoutStyle, Modifiers, Painter, Rgba, Role, Semantics, Signal, Tween, View, Visual, effect,
    signal, tween,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::focus_ring::hugging_focus_ring;
use crate::hover::{Hover, blended};
use crate::icon::square;
use crate::look::{ThemeSource, theme_source};
use crate::show_when;
use crate::theme::{SPACE, TypeRole};

const CHEVRON_DP: f32 = 16.0;

const CHEVRON_STROKE_DP: f32 = 1.75;

/// How far each arm of the chevron reaches from the middle, as a share of its box.
const CHEVRON_REACH: f32 = 0.15;

/// The chevron's quarter turn from right to down.
const TURN: Tween = Tween::new(150, Easing::EaseOut);

const TITLE_WEIGHT: u16 = 500;

type BodyBuilder = Box<dyn FnOnce(&mut BuildCx, Signal<bool>) -> ElementId>;

/// An expander: see [`expander`].
#[must_use]
pub struct Expander {
    title: Rc<dyn Fn() -> String>,
    body: BodyBuilder,
    expanded: Option<Signal<bool>>,
}

/// A row with a chevron and `title` that shows and hides the view `body` returns. It starts closed.
///
/// The body is built each time the expander opens and dropped when it closes. State that must
/// outlive a close belongs in a signal made outside `body`. A signal that `body` reads does not
/// rebuild it.
///
/// A tap, Enter and Space toggle it. While the row has the focus, Right opens it and Left closes
/// it.
///
/// Screen readers get a button with the name `title`. Its [expanded
/// state](framebind_core::Semantics::expanded) is set, but no platform reports it yet.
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
    /// Uses the app's signal `state` for whether it is open. Without it the expander keeps its own.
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

/// An arrow toward the state it is already in is not consumed.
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
    cx.bind_semantics(text, hidden);
    cx.bind_layout(text, || LayoutStyle {
        grow: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    text
}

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

/// The canvas reads the turn while it paints, so a toggle rebuilds nothing.
fn build_chevron(cx: &mut BuildCx, source: ThemeSource, open: Signal<bool>) -> ElementId {
    let turn = Turn::new(cx, open);
    let canvas = cx.canvas(square(CHEVRON_DP), move |p| {
        draw_chevron(p, turn.at(), source.get().colors.on_surface_muted)
    });
    cx.set_pass_through(canvas, true);
    canvas
}

/// From 0 (closed) to 1 (open). Jumps while reduce motion is on.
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

/// Points right at 0 and down at 1.
fn draw_chevron(p: &mut Painter<'_>, at: f32, color: Rgba) {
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
