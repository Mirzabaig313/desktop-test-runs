//! The box a look draws for an on and off control in place of a track, and the checkbox's box and
//! the radio's ring: their fill, border and corners, the mark of a checked or mixed box and the
//! dot of a chosen radio.

use framebind_core::{IconData, PaintRect, Painter, Rgba, Visual};

use crate::control_styles::{CheckboxStyle, RadioStyle};
use crate::hover::{blended, over};
use crate::icons;
use crate::theme::{ColorRole, Colors, Theme};

/// The corner radius of a checkbox, in dp. A look that draws a checkbox in place of a track gives
/// the box's size in its switch style and no radius; a 16 dp box is about this round.
pub(crate) const CHECKBOX_RADIUS_DP: f32 = 4.0;

/// The width of an empty checkbox's border, in dp.
pub(crate) const CHECKBOX_LINE_DP: f32 = 1.0;

/// The space between a checkbox and its mark, in dp.
pub(crate) const CHECK_INSET_DP: f32 = 2.0;

/// The box's fill by state, its border while empty and its corners, over `visual`.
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

/// What a checkbox's box or a radio's ring shows: filled (checked, mixed or chosen), pressed, and
/// how strongly it is under the pointer, 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BoxState {
    pub(crate) filled: bool,
    pub(crate) pressed: bool,
    pub(crate) hover: f32,
}

/// A checkbox's box by state, sized by `style`: filled in `ControlAccent` (`PrimaryPressed`
/// while pressed); empty in `Surface` with the style's border, `FillPressed` while pressed, and
/// `Hover` with an `OnSurface` border under the pointer.
pub(crate) fn checkbox_visual(
    visual: Visual,
    c: &Colors,
    style: &CheckboxStyle,
    state: BoxState,
) -> Visual {
    let border = choice_border(c, style.border_role, style.line_width, state);
    shaped(visual, choice_fill(c, state), border, style.radius)
}

/// A radio's ring by state, sized by `style`: the checkbox's fills and border, with corners that
/// make a circle. A chosen radio is filled and has no border; its dot is [`draw_dot`].
pub(crate) fn radio_visual(
    visual: Visual,
    c: &Colors,
    style: &RadioStyle,
    state: BoxState,
) -> Visual {
    let border = choice_border(c, style.border_role, style.line_width, state);
    shaped(visual, choice_fill(c, state), border, style.size / 2.0)
}

/// The fill of a checkbox or a radio: `ControlAccent` while filled, `PrimaryPressed` when it is
/// pressed too; `Surface` while empty, `FillPressed` when pressed and `Hover` under the pointer.
fn choice_fill(c: &Colors, state: BoxState) -> Rgba {
    match (state.filled, state.pressed) {
        (true, true) => c.primary_pressed,
        (true, false) => c.control_accent,
        (false, true) => c.fill_pressed,
        (false, false) => empty_fill(c, state.hover),
    }
}

/// `Surface`, with `Hover` over it at the strength `hover`.
fn empty_fill(c: &Colors, hover: f32) -> Rgba {
    let lit = over(c.hover, Some(c.surface));
    blended(Some(c.surface), lit, hover).unwrap_or(lit)
}

/// The border of an empty checkbox or radio: `role`, or `OnSurface` under the pointer. A filled
/// one has none.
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

/// The fill, the border and the corners of a box, over `visual`.
fn shaped(visual: Visual, fill: Rgba, border: Option<(f32, Rgba)>, radius: f32) -> Visual {
    visual.background(fill).border(border).radii([radius; 4])
}

/// The check of a checked box, in the checkbox style's mark role, inside the box.
pub(crate) fn draw_check(p: &mut Painter<'_>, theme: &Theme) {
    draw_mark(p, theme, icons::CHECK, CHECK_INSET_DP);
}

/// `mark` in the checkbox style's mark role (`SwitchKnob` by default), `inset` dp inside the box
/// on each side.
pub(crate) fn draw_mark(p: &mut Painter<'_>, theme: &Theme, mark: IconData, inset: f32) {
    let (width, height) = p.size();
    let rect = PaintRect::new(inset, inset, width - 2.0 * inset, height - 2.0 * inset);
    p.icon(
        mark,
        rect,
        theme.colors.get(theme.controls.checkbox.mark_role),
    );
}

/// The chosen radio's centre: a disc of `diameter` dp in the radio style's mark role
/// (`SwitchKnob` by default), in the middle of the ring.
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
