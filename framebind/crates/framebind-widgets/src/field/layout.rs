//! The layout and the look of the field's box and its viewport.

use framebind_core::{
    Align, BuildCx, Cursor, Dimension, Direction, Edges, ElementId, EnabledValue, LayoutFrame,
    LayoutStyle, Offsets, Position, Rgba, Signal, Transform, Visual,
};

use super::autofill::tinted;
use super::caret::has_keyboard;
use super::enabled::{box_opacity, is_enabled};
use super::error::room_below;
use super::{Parts, Reader};
use crate::containers::{fill_parent, hidden};
use crate::controls::{Reach, bind_target_reach};
use crate::hover::{Hover, blended};
use crate::look::ThemeSource;
use crate::theme::{ColorRole, Colors, RADIUS, SPACE, Theme, TypeRole};

pub(super) fn fill_viewport(cx: &mut BuildCx, p: Parts, placeholder: Option<Reader>) {
    let Parts {
        viewport,
        text,
        empty,
        source,
        multiline,
        ..
    } = p;
    // Below the text, so the caret shows over it.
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
        // The box already has it as its name.
        cx.bind_semantics(hint, hidden);
        kids.push(hint);
    }
    kids.push(text);
    cx.set_children(viewport, &kids);
}

/// The room at the box's end for the eye, in dp. Read it inside the box's layout binding.
fn eye_room(eye_frame: Option<Signal<LayoutFrame>>, min_target: f32) -> f32 {
    eye_frame.map_or(min_target, |frame| frame.get().w.max(min_target))
}

/// Centres one line in the look's control height. It reads the type scale and not the laid-out
/// line, so a larger font scale grows the box and does not squeeze the text.
fn vertical_padding(theme: &Theme) -> f32 {
    let body = theme.type_scale.body;
    let line = body.size * body.line_height;
    ((theme.controls.control_height - line) / 2.0).clamp(0.0, SPACE.m)
}

/// Shows the default cursor over a disabled field. The field's own cursor is set once, at the
/// build, so a cover goes over the text. While the field is enabled, input passes through it.
pub(super) fn build_cursor_cover(
    cx: &mut BuildCx,
    enabled: EnabledValue,
    source: ThemeSource,
) -> ElementId {
    let cover = cx.element();
    cx.bind_layout(cover, fill_parent);
    cx.bind_semantics(cover, hidden);
    cx.set_cursor(cover, Cursor::Default);
    cx.bind_pass_through(cover, move || enabled.get());
    // As far as the field itself is hit.
    bind_target_reach(cx, cover, source, Reach::Vertical);
    cover
}

/// The border's colour without the focus. Only a `FieldBorder` reacts to the pointer.
fn border_color(c: &Colors, role: ColorRole, hover: f32) -> Rgba {
    let rest = c.get(role);
    if role != ColorRole::FieldBorder {
        return rest;
    }
    blended(Some(rest), c.field_border_hover, hover).unwrap_or(rest)
}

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
        env,
        error_line,
        eye_frame,
        enabled,
        search,
        filled,
        ..
    } = p;
    cx.bind_layout(field, move || {
        let theme = source.get();
        let controls = theme.controls;
        let pad = vertical_padding(&theme);
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            // Between the text and the magnifier.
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
            // The error line is placed outside the box.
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
    let hover = Hover::new();
    let shows_hover = move || is_enabled(enabled) && !focused.get();
    hover.follow_while(cx, field, shows_hover);
    cx.set_cursor(field, Cursor::Text);
    // As AppKit's focus ring, it shows only in a window that has the keyboard.
    let lit = move || focused.get() && has_keyboard(env);
    cx.bind_visual(field, move || {
        let theme = source.get();
        let c = theme.colors;
        let edge = |role| border_color(&c, role, hover.strength(shows_hover()));
        let (fill, radius, border) = if search {
            let look = theme.controls.search;
            let border = look.border.map(|role| match lit() {
                true => (2.0, c.primary),
                false => (theme.controls.border_width, edge(role)),
            });
            let radius = if look.capsule {
                RADIUS.full
            } else {
                theme.radius.m
            };
            (c.get(look.fill), radius, border)
        } else {
            let border = if lit() {
                (2.0, c.primary)
            } else {
                (1.0, edge(ColorRole::FieldBorder))
            };
            (c.surface, theme.radius.m, Some(border))
        };
        Visual::default()
            .background(tinted(fill, &c, filled))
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
