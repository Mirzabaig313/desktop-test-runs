//! The field's box and its viewport: the placeholder, the layout, the border and the clip.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, LayoutFrame, LayoutStyle, Offsets, Position,
    Signal, Transform, Visual,
};

use super::enabled::box_opacity;
use super::error::room_below;
use super::{Parts, Reader};
use crate::containers::hidden;
use crate::controls::{Reach, bind_target_reach};
use crate::theme::{RADIUS, SPACE, Theme, TypeRole};

/// The viewport's children: the placeholder (if the app gave one), then the text.
pub(super) fn fill_viewport(cx: &mut BuildCx, p: Parts, placeholder: Option<Reader>) {
    let Parts {
        viewport,
        text,
        empty,
        source,
        multiline,
        ..
    } = p;
    // The placeholder paints first, so the caret shows over it.
    let mut kids = Vec::new();
    if let Some(read) = placeholder {
        let hint = cx.text(
            move || {
                if empty.get() { read() } else { String::new() }
            },
            move || {
                let t = source.get();
                let style = t
                    .type_scale
                    .get(TypeRole::Body)
                    .text_style()
                    .with_max_lines((!multiline).then_some(1));
                (style, t.colors.on_surface_muted)
            },
        );
        cx.bind_layout(hint, || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                start: Some(0.0),
                end: Some(0.0),
                top: Some(0.0),
                ..Offsets::default()
            },
            ..LayoutStyle::default()
        });
        // It is the field's label already.
        cx.bind_semantics(hint, hidden);
        kids.push(hint);
    }
    kids.push(text);
    cx.set_children(viewport, &kids);
}

/// The room the box keeps at its end for the eye, in dp: the eye's width as last laid out, and
/// at least `min_target`, the look's smallest touch target. Read inside the box's layout
/// binding.
fn eye_room(eye_frame: Option<Signal<LayoutFrame>>, min_target: f32) -> f32 {
    eye_frame.map_or(min_target, |frame| frame.get().w.max(min_target))
}

/// The padding above and below the text, in dp: what centres one body line in the look's
/// control height, at most `SPACE.m`. It reads the type scale, not the laid-out line, so a
/// larger font scale grows the box instead of squeezing the text.
fn vertical_padding(theme: &Theme) -> f32 {
    let body = theme.type_scale.body;
    let line = body.size * body.line_height;
    ((theme.controls.control_height - line) / 2.0).clamp(0.0, SPACE.m)
}

/// The box's layout (with the room its error line takes below it), border (1 dp `FieldBorder`,
/// 2 dp `Primary` while focused) and opacity (dimmed while disabled), the text's, and the viewport's clip and
/// scroll.
pub(super) fn style_box(cx: &mut BuildCx, p: Parts) {
    let Parts {
        field,
        viewport,
        text,
        secret,
        multiline,
        source,
        scroll,
        focused,
        error_line,
        eye_frame,
        enabled,
        search,
        ..
    } = p;
    cx.bind_layout(field, move || {
        let theme = source.get();
        let controls = theme.controls;
        let pad = vertical_padding(&theme);
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            // A search field's magnifier sits before the text, its clear button after it.
            gap: if search { SPACE.s } else { 0.0 },
            padding: Edges {
                top: pad,
                end: if secret {
                    eye_room(eye_frame, controls.min_target)
                } else if search {
                    controls.control_height
                } else {
                    SPACE.l
                },
                bottom: pad,
                start: if search { SPACE.m } else { SPACE.l },
            },
            min_height: Dimension::Dp(controls.control_height),
            // Room for the error line, which is placed outside the box.
            margin: Edges {
                bottom: room_below(error_line),
                ..Edges::ZERO
            },
            ..LayoutStyle::default()
        }
    });
    bind_target_reach(cx, field, source, Reach::Vertical);
    cx.bind_layout(text, || LayoutStyle {
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(field, move || {
        let theme = source.get();
        let c = theme.colors;
        let (fill, radius, border) = if search {
            let look = theme.controls.search;
            let border = look.border.map(|role| match focused.get() {
                true => (2.0, c.primary),
                false => (theme.controls.border_width, c.get(role)),
            });
            let radius = if look.capsule {
                RADIUS.full
            } else {
                theme.radius.m
            };
            (c.get(look.fill), radius, border)
        } else {
            let border = if focused.get() {
                (2.0, c.primary)
            } else {
                (1.0, c.field_border)
            };
            (c.surface, theme.radius.m, Some(border))
        };
        // Over everything in the box: the text, the placeholder, the eye, the error line.
        Visual::default()
            .background(fill)
            .radii([radius; 4])
            .border(border)
            .opacity(box_opacity(enabled))
    });
    cx.bind_visual(viewport, || Visual::default().clip(true));
    cx.bind_transform(viewport, move || {
        let s = scroll.get();
        if multiline {
            Transform::translate(0.0, -s)
        } else {
            Transform::translate(-s, 0.0)
        }
    });
}
