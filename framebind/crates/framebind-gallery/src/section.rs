//! A labelled section for a group that is not a list of rows (fields in a card, buttons in a
//! card), as the Fields, Lab and Desktop pages show it. The page's top bar is
//! [`page_bar`](crate::layout::page_bar).

use framebind_core::{
    Align, BuildCx, Direction, Edges, ElementId, LayoutStyle, Role, Semantics, View,
};
use framebind_widgets::{caption, theme_source};

/// How far a section's label sits in from the card's edge, and the space under it, in dp: the
/// numbers of a `list_section`'s label line, so a section here lines up with one.
const LABEL_INSET_DP: f32 = 4.0;
const LABEL_GAP_DP: f32 = 8.0;

/// The weight of a section's label.
const LABEL_WEIGHT: u16 = 500;

/// A section: the `label` in caption type, with `hint` at the end of its line when there is
/// one, above `body`, which is the section's card. To accessibility services it is a group named
/// by the label; the visible label and hint are not read again.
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

/// The label line: the label, then the hint pushed to the end, with the gap above that
/// separates a section from the one before it.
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
    cx.bind_semantics(line, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    line
}
