//! The box of a checkbox and the ring of a radio, with their marks. Also the box that a look draws
//! in place of a switch's track.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, ElementId, IconData, LayoutStyle, PaintRect, Painter,
    Rgba, Visual,
};

use crate::containers::hidden;
use crate::control_styles::{CheckboxStyle, RadioStyle};
use crate::hover::{blended, over};
use crate::icons;
use crate::look::ThemeSource;
use crate::theme::{ColorRole, Colors, SPACE, Theme, TypeRole};

/// For a box in place of a switch's track: the switch style has no radius.
pub(crate) const CHECKBOX_RADIUS_DP: f32 = 4.0;

pub(crate) const CHECKBOX_LINE_DP: f32 = 1.0;

pub(crate) const CHECK_INSET_DP: f32 = 2.0;

/// The box in place of a switch's track.
pub(crate) fn box_visual(visual: Visual, c: &Colors, state: BoxState) -> Visual {
    let fill = match (state.filled, state.pressed) {
        (true, false) => c.control_accent,
        (true, true) => c.primary_pressed,
        (false, false) => empty_fill(c, state.hover),
        (false, true) => c.surface_pressed,
    };
    let border = (!state.filled).then_some((CHECKBOX_LINE_DP, c.field_border));
    shaped(visual, fill, border, CHECKBOX_RADIUS_DP)
}

/// What a box or a ring shows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BoxState {
    pub(crate) filled: bool,
    pub(crate) pressed: bool,
    pub(crate) hover: f32,
}

/// A checkbox's box.
pub(crate) fn checkbox_visual(
    visual: Visual,
    c: &Colors,
    style: &CheckboxStyle,
    state: BoxState,
) -> Visual {
    let border = choice_border(c, style.border_role, style.line_width, state);
    shaped(visual, choice_fill(c, state), border, style.radius)
}

/// A radio's ring. [`draw_dot`] draws its dot.
pub(crate) fn radio_visual(
    visual: Visual,
    c: &Colors,
    style: &RadioStyle,
    state: BoxState,
) -> Visual {
    let border = choice_border(c, style.border_role, style.line_width, state);
    shaped(visual, choice_fill(c, state), border, style.size / 2.0)
}

/// The fill of a checkbox or a radio.
fn choice_fill(c: &Colors, state: BoxState) -> Rgba {
    match (state.filled, state.pressed) {
        (true, true) => c.primary_pressed,
        (true, false) => c.control_accent,
        (false, true) => c.fill_pressed,
        (false, false) => empty_fill(c, state.hover),
    }
}

/// `hover` is a strength from 0 to 1.
fn empty_fill(c: &Colors, hover: f32) -> Rgba {
    let lit = over(c.hover, Some(c.surface));
    blended(Some(c.surface), lit, hover).unwrap_or(lit)
}

/// The border of a checkbox or a radio. A filled one has none.
fn choice_border(
    c: &Colors,
    role: ColorRole,
    line_width: f32,
    state: BoxState,
) -> Option<(f32, Rgba)> {
    if state.filled {
        return None;
    }
    let color = blended(Some(c.get(role)), c.on_surface, state.hover);
    color.map(|color| (line_width, color))
}

fn shaped(visual: Visual, fill: Rgba, border: Option<(f32, Rgba)>, radius: f32) -> Visual {
    visual.background(fill).border(border).radii([radius; 4])
}

/// The check of the box in place of a switch's track.
pub(crate) fn draw_check(p: &mut Painter<'_>, theme: &Theme) {
    draw_mark(p, theme, icons::CHECK, CHECK_INSET_DP);
}

/// Draws `mark` `inset` dp inside the box.
pub(crate) fn draw_mark(p: &mut Painter<'_>, theme: &Theme, mark: IconData, inset: f32) {
    let (width, height) = p.size();
    let rect = PaintRect::new(inset, inset, width - 2.0 * inset, height - 2.0 * inset);
    p.icon(
        mark,
        rect,
        theme.colors.get(theme.controls.checkbox.mark_role),
    );
}

/// The dot of a chosen radio, `diameter` dp wide.
pub(crate) fn draw_dot(p: &mut Painter<'_>, theme: &Theme, diameter: f32) {
    let (width, height) = p.size();
    let rect = PaintRect::new(
        (width - diameter) / 2.0,
        (height - diameter) / 2.0,
        diameter,
        diameter,
    );
    p.fill_rect(
        rect,
        [diameter / 2.0; 4],
        theme.colors.get(theme.controls.radio.mark_role),
    );
}

/// The line of a checkbox or a radio with its label, at least `target` dp tall and wide.
pub(crate) fn line_layout(target: f32) -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        gap: SPACE.s,
        min_height: Dimension::Dp(target),
        min_width: Dimension::Dp(target),
        ..LayoutStyle::default()
    }
}

/// The label, hidden from screen readers since the control already has its name.
pub(crate) fn build_label(
    cx: &mut BuildCx,
    source: ThemeSource,
    label: &Rc<dyn Fn() -> String>,
) -> ElementId {
    let read = Rc::clone(label);
    let text = cx.text(
        move || read(),
        move || {
            let theme = source.get();
            let style = theme.type_scale.get(TypeRole::Body).text_style();
            (style, theme.colors.on_surface)
        },
    );
    cx.bind_semantics(text, hidden);
    cx.bind_layout(text, || LayoutStyle {
        grow: 1.0,
        shrink: 1.0,
        min_width: Dimension::Dp(0.0),
        ..LayoutStyle::default()
    });
    text
}
