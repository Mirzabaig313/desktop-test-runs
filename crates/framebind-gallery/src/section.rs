//! A labelled section for a card that is not a list of rows.

use framebind_core::{
    Align, BuildCx, Direction, Edges, ElementId, LayoutStyle, Role, Semantics, View,
};
use framebind_widgets::{caption, theme_source};

use crate::hide_from_readers;

/// The label's inset and the space under it in dp, as in a `list_section`.
const LABEL_INSET_DP: f32 = 4.0;
const LABEL_GAP_DP: f32 = 8.0;

const LABEL_WEIGHT: u16 = 500;

/// A `label`, with `hint` at the end of its line, above `body`. To a screen reader it is a group
/// with the label's name.
pub(crate) fn section(
    label: &'static str,
    hint: Option<&'static str>,
    body: impl View,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let header = label_line(cx, label, hint);
        let body = body.build(cx);
        let section = cx.element();
        cx.set_children(section, &[header, body]);
        cx.bind_layout(section, || LayoutStyle {
            direction: Direction::Column,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(section, move || Semantics {
            role: Role::Group,
            label: Some(label.to_owned()),
            ..Semantics::default()
        });
        section
    }
}

fn label_line(cx: &mut BuildCx, label: &'static str, hint: Option<&'static str>) -> ElementId {
    let source = theme_source(cx);
    let mut parts = vec![caption(label).weight(LABEL_WEIGHT).build(cx)];
    if let Some(hint) = hint {
        let gap = cx.element();
        cx.bind_layout(gap, || LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        });
        parts.push(gap);
        parts.push(caption(hint).build(cx));
    }
    let line = cx.element();
    cx.set_children(line, &parts);
    cx.bind_layout(line, move || LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        padding: Edges {
            top: source.get().controls.list.section_gap,
            bottom: LABEL_GAP_DP,
            start: LABEL_INSET_DP,
            end: LABEL_INSET_DP,
        },
        ..LayoutStyle::default()
    });
    hide_from_readers(cx, line);
    line
}
